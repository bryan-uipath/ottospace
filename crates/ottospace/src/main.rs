//! Imperative shell: draws the workspace, hosts other apps' windows in panes, and turns input
//! (mouse, keys, control socket) into `ottospace_core` actions. State rules live in the core.
//!
//! An app pane shows its parked window's SCK stream. Clicking it moves the real window over the
//! pane ("live") and replays the click; clicking ottospace itself parks it again.

// The state snapshot is one `json!` with more keys than the default limit expands.
#![recursion_limit = "512"]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use conversation::NativeInput;
use core_foundation::base::TCFType;
use core_video::pixel_buffer::{CVPixelBuffer, CVPixelBufferRef};
use gpui::{
    AnyElement, AnyView, App, Application, AssetSource, BorderStyle, Bounds, BoxShadow, ClickEvent, ContentMask,
    Context, CursorStyle, DispatchPhase, Div, ElementId, FocusHandle, FontWeight, KeyBinding, KeyDownEvent, Keystroke,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, ScrollDelta, ScrollHandle, ScrollWheelEvent,
    SharedString, Size, Stateful, Subscription, TitlebarOptions, Window, WindowBounds, WindowOptions, actions, canvas,
    div, fill, img, point, prelude::*, px, quad, relative, size, surface, svg, transparent_black,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use ottospace_core::agent_mode::AppUse;
use ottospace_core::ax::{Pick, Shortcut};
use ottospace_core::calendar::DayStep;
use ottospace_core::clip::{self, Verb};
use ottospace_core::compose;
use ottospace_core::edit::{self, Edit};
use ottospace_core::features::Feature;
use ottospace_core::fill;
use ottospace_core::hosted::{self as hosting, Click};
use ottospace_core::hosts::Ask;
use ottospace_core::inline_input::InlineInput;
use ottospace_core::key_use::{Binding, Line};
use ottospace_core::keys::{self, FilterKey, Mods};
use ottospace_core::list::{ListKey, list_key};
use ottospace_core::model::reorder::ReorderItem;
use ottospace_core::model::repo_dots::{Look, Looks};
use ottospace_core::model::zones::RailFocus;
use ottospace_core::model::{CONFIRM_UP, Glyph, Owner, Space, TabAt, repo_dots};
use ottospace_core::notice::{self, Notice};
use ottospace_core::pr_links::Link;
use ottospace_core::repos::{Checkout, Repo};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::rules::{self, Facts};
use ottospace_core::scrollbar::{Extent, key_step};
use ottospace_core::settings::Installed;
use ottospace_core::sneak::{SneakKey, sneak_key};
use ottospace_core::tasks::{
    Assign, Caller, Group, Heading, MAX_TITLE, PENDING_LINES, Pending, RowAction, RunFold, State, Task, TaskId, TaskRow,
};
use ottospace_core::terminal::{
    Button, CellPoint, Pointer, VisualKey, cell_at, clears_selection, edge_scroll, press, press_is_the_programs,
    visual_key,
};
use ottospace_core::{
    Action, Axis, Dir, Effect, Kind, Mode, Model, Node, Origin, Pane, PaneId, PickItem, Picker, Rect, Section, Zone,
    cadence, double_cmd, theme,
    titlebar::{self, TitleBar},
};
use ottospace_mac::window::{Mouse, MouseKind};
use ottospace_mac::{ax, capture, display, hotkey, icon, input, recovery};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use screencapturekit::cm::CMSampleBufferSCExt;
use screencapturekit::prelude::*;

use crate::apps::Which;
use crate::look::rgb;

mod agent_mode;
mod agents_section;
mod all_clear;
mod app_wheel;
mod applets;
mod apps;
mod ask_panel;
mod audit;
mod awake;
mod ax_debug;
mod ax_mode;
mod boxes_gpu;
mod btw;
mod bug;
mod calendar;
mod call_mode;
mod caps_return;
mod changes;
mod chat_page;
mod chat_trace;
mod child;
mod city;
mod city_gpu;
mod city_replay;
mod city_text;
mod clipboard;
mod clone;
mod collect;
mod commands;
mod comment;
mod config;
mod config_ts;
mod confirm;
mod control;
mod conversation;
mod cookie_import;
mod curtain;
mod desktop;
mod devtools_bridge;
mod dial;
mod dialog;
mod dictate;
mod dictate_card;
mod dictate_live;
mod dictate_media;
mod divider;
mod dock;
mod drawer_rail;
mod ear;
mod editing;
mod editor;
mod event_log;
mod evidence;
mod explorer_pane;
mod factories;
mod factory_floor;
mod factory_land;
mod factory_store;
mod features;
mod field;
mod finish;
mod float_panel;
mod fly;
mod follows;
mod freeze;
mod ghost;
mod give_back;
mod go_back;
mod goto;
mod highlight;
mod history;
mod home;
mod host_window;
mod inspector;
mod key_use;
mod keycaps;
mod keychain;
mod language;
mod layout_file;
mod listen;
mod listen_file;
mod listen_live;
mod listen_meter;
mod live;
mod local_access;
mod look;
mod machines;
mod markdown;
mod mcp;
mod menus;
mod model_files;
mod models_read;
mod motion;
mod new_task;
mod notices;
mod outline;
mod overlays;
mod own_sections;
mod own_status;
mod pane_record;
mod pane_slide;
mod pane_tabs;
mod parakeet;
mod pass;
mod pick;
mod picture;
mod pop_ups;
mod pr_threads;
mod profile_rules;
mod program_edit;
mod progress;
mod projects;
mod prs;
mod prs_watch;
mod recolour;
mod record;
mod remote;
mod reorder;
mod repos;
mod review_pane;
mod review_post;
mod routines;
mod row_menu;
mod running;
#[cfg(test)]
mod scratch;
mod scrollbar;
mod seal;
mod service;
mod sessions;
mod shell_setup;
mod side_rail;
mod signal_pipe;
mod slide;
mod slot_icon;
mod slot_panes;
mod sneak;
mod sneak_apps;
mod speech_compare;
mod speech_helper;
mod stack_fetch;
mod stack_owners;
mod stack_strip;
mod stall;
mod status_bar;
mod strays;
mod surge;
mod syntax;
mod tags;
mod talk;
mod task_names;
mod task_store;
mod task_times;
mod terminal;
mod text_runs;
mod themes;
mod toast;
mod trace;
mod typing;
mod typing_log;
mod ui;
mod unsaved;
mod usage_read;
mod uses;
mod viewer;
mod viewer_picture;
mod warm_target;
mod watchdog;
mod web;
mod web_scheme;
mod week_focus;
mod whisper;
mod words;
mod workbook;
mod workers;
mod worktree;
mod zen;
mod zoom;
use control::{Call, MouseAction, PaneKind, Request};
use terminal::Terminal;

/// Latest captured frame, handed from SCK's queue to the UI thread.
struct Frame(CVPixelBuffer);
// CVPixelBuffer is a CF object; retain/release are thread-safe.
unsafe impl Send for Frame {}

/// The part of the window a stream frame shows: its size in points, below `crop` points.
#[derive(Clone, Copy, Default)]
struct Shows {
    size: (f64, f64),
    crop: f64,
}

/// The frame held and what it shows, and what the stream is set to show. One lock: a frame is
/// checked against, and stamped with, the configuration of its time.
#[derive(Default)]
struct Held {
    frame: Option<(Frame, Shows)>,
    asked: Shows,
}

#[derive(Default)]
struct Latest {
    frame: Mutex<Held>,
    dirty: AtomicBool,
    /// Configured stream size as `width << 32 | height`. Frames of any other size are transitional
    /// (mid-reconfigure or mid-move) and render as a small window on black, so they're dropped.
    expected: AtomicU64,
    /// When the stream last said anything, a frame or "nothing changed" (milliseconds since
    /// 1970). It says nothing while its window is not drawn: minimised, or on another Space.
    seen: AtomicU64,
    /// What the stream has sent, frames and "nothing changed": a test run shows that a live
    /// window's stream sends none and starts again as it parks.
    samples: AtomicU64,
    /// The frame held is from before the stream last started: a capture waits for a new one.
    old: AtomicBool,
}

impl Latest {
    fn expect(&self, config: &SCStreamConfiguration) {
        let source = config.source_rect();
        if let Ok(mut held) = self.frame.lock() {
            held.asked = Shows { size: (source.size.width, source.size.height), crop: source.origin.y };
            self.expected.store((config.width() as u64) << 32 | config.height() as u64, Relaxed);
        }
    }
}

struct Output(Arc<Latest>);

impl SCStreamOutputTrait for Output {
    fn did_output_sample_buffer(&self, sample: CMSampleBuffer, _: SCStreamOutputType) {
        self.0.seen.store(now_ms(), Relaxed);
        self.0.samples.fetch_add(1, Relaxed);
        let ptr = sample.image_buffer_ptr_borrowed();
        if ptr.is_null() {
            return; // idle frames carry no image
        }
        let buffer = unsafe { CVPixelBuffer::wrap_under_get_rule(ptr as CVPixelBufferRef) };
        let size = (buffer.get_width() as u64) << 32 | buffer.get_height() as u64;
        // Held only if of the size asked, its content of the asked shape (not the old window scaled
        // to fit); one held that no longer shows what is asked is drawn at its own size (`held`).
        if let Ok(mut held) = self.0.frame.lock() {
            let (w, h) = held.asked.size;
            let shape = if h > 0.0 { w / h } else { 0.0 };
            let content = sample.content_rect().map(|c| (c.size.width, c.size.height));
            if size != self.0.expected.load(Relaxed) || content.is_some_and(|c| !hosting::of_shape(shape, c)) {
                return;
            }
            held.frame = Some((Frame(buffer), held.asked));
            self.0.old.store(false, Relaxed);
            self.0.dirty.store(true, Relaxed);
        }
    }
}

/// Stream config showing `size` points of the window at `scale` (Retina = 2), from its top left
/// below its top `crop` points (the title bar), never scaled: a window that refused the pane's
/// size (Outlook's minimum) looks as it does when it is live. `scale` is the pane's display's:
/// the picture has the pixels the pane is drawn with (`hosted::capture_pixels`).
fn stream_config(size: CGSize, crop: f64, scale: f64) -> SCStreamConfiguration {
    let (width, height) = hosting::capture_pixels((size.width, size.height), scale);
    // 420f is the only format gpui's surface renderer accepts.
    SCStreamConfiguration::new()
        .with_width(width)
        .with_height(height)
        .with_scales_to_fit(true)
        .with_pixel_format(PixelFormat::YCbCr_420f)
        .with_fps(60)
        .with_source_rect(screencapturekit::cg::CGRect::new(0.0, crop, size.width, size.height))
}

fn to_cg(size: gpui::Size<Pixels>) -> CGSize {
    CGSize::new(f32::from(size.width) as f64, f32::from(size.height) as f64)
}

/// Shell half of an app pane: the window, its stream and parking state.
struct Hosted {
    window_id: u32,
    title: String,
    /// Whose window it is: the app's bundle id, if it has one, and its name as the Apps list has it.
    bundle: Option<String>,
    app: String,
    window: ax::Window,
    /// Its facts as hosted, for the slot its pane becomes when it closes (`Action::WindowGone`).
    seen: ottospace_core::slot::Seen,
    original: CGRect,
    /// The window was off screen when hosted: `original` is the middle of the main screen.
    off_screen: bool,
    latest: Arc<Latest>,
    stream: SCStream,
    /// The stream is stopped while the window is live: a captured window loses quick clicks
    /// (Finder misses double-clicks). Holds what the stream was configured to show then.
    paused: Option<(CGSize, f64)>,
    pid: i32,
    /// Window corner radius in points, for masking the stream's black corners.
    radius: f64,
    /// Height of the window's plain native title bar (0: none to crop), measured once.
    bar: f64,
    /// Title-bar crop the window was parked and the stream configured with.
    crop: f64,
    /// Body bounds in window-content coordinates, captured during prepaint.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Size the window was parked at, to re-park only when the pane resizes.
    parked_size: CGSize,
    /// The part of the window the stream shows, in points: no larger than the pane or the window.
    shown: CGSize,
    /// The title-bar crop the stream shows it with.
    shown_crop: f64,
    /// The pixels a point the stream captures at: ottospace's display's when it was configured.
    shown_scale: f64,
    /// The window's content size when `shown` was last worked out, for the corner mask.
    content: CGSize,
    /// How often `window_frame` read the window's frame.
    frame_reads: u64,
    /// The last size, crop and scale the stream refused, so the same one is not asked for every check.
    refused: Option<(CGSize, f64, f64)>,
    /// Where the preview was last drawn, in window-content coordinates.
    preview: Rc<Cell<Bounds<Pixels>>>,
    /// Last pane content rect the live window was placed over, to re-place only on change.
    placed: CGRect,
    /// Where it was last parked: it parks again when the spot moves (`display::parking_spot`).
    parked_at: CGPoint,
    /// The width the window kept when its pane asked for less: no split may leave it narrower.
    min_width: Option<f64>,
    /// Its app's accessibility mode, while ottospace has it on and the app animates moves with it
    /// on (Chrome): turned off around each park or move, on again after.
    ax_moves: Option<ottospace_core::ax_mode::Attribute>,
}

impl Hosted {
    /// Every way a window is hosted: a failure goes in the log, by the window's number only (why
    /// may be ScreenCaptureKit's text, which the log cannot vouch for).
    fn new(target: capture::Target) -> Result<Self, String> {
        let id = target.id;
        Self::start(target).inspect_err(|_| event_log::event("host_failed", serde_json::json!({ "window": id })))
    }

    fn start(target: capture::Target) -> Result<Self, String> {
        let capture::Target { window, sc_window, id } = target;
        let found = window.frame().ok_or("could not read window frame")?;
        // Found parked or off screen (left so by a crash, or a window the app re-made where the
        // old one was parked): it goes back to the middle of the main screen instead.
        let screens = recovery::screens();
        let off_screen = !ottospace_core::restore::reachable(recovery::to_frame(found), &screens.visible);
        let original = match off_screen {
            true => recovery::to_rect(ottospace_core::restore::centred(recovery::to_frame(found), screens.main)),
            false => found,
        };
        let latest = Arc::new(Latest::default());
        let radius = capture::corner_radius(&sc_window, 2.0).unwrap_or(0.0);
        let bar = title_bar(&window);
        eprintln!(
            "hosting window {id}: corner radius {radius:.1}pt, title bar {bar}pt, found at {found:?}, off screen {off_screen}"
        );
        let filter = SCContentFilter::create().with_window(&sc_window).build().map_err(|e| format!("{e:?}"))?;
        // Resized to the pane on park.
        let config = stream_config(original.size, 0.0, 2.0);
        latest.expect(&config);
        let mut stream = SCStream::new(&filter, &config).map_err(|e| format!("{e:?}"))?;
        stream.add_output_handler(Output(latest.clone()), SCStreamOutputType::Screen).map_err(|e| format!("{e:?}"))?;
        stream.start_capture().map_err(|e| format!("{e:?}"))?;
        let title = window.title().filter(|t| !t.is_empty()).unwrap_or_else(|| format!("window {id}"));
        let pid = window.pid();
        let (bundle, _) = ax::app_identity(pid);
        let app = capture::name_of(pid).unwrap_or_default();
        give_back::remember(pid, id, recovery::to_frame(original));
        let seen = ottospace_core::slot::Seen {
            pid,
            window: id,
            title: String::new(),
            identifier: window.identifier(),
            subrole: window.subrole().unwrap_or_default(),
            frame: recovery::to_frame(original),
            sheet: window.sheet(),
        };
        Ok(Self {
            seen,
            window_id: id,
            off_screen,
            title,
            bundle,
            app,
            window,
            original,
            latest,
            paused: None,
            stream,
            pid,
            radius,
            bar,
            crop: 0.0,
            bounds: Rc::default(),
            parked_size: CGSize::ZERO,
            shown: original.size,
            shown_crop: 0.0,
            shown_scale: 2.0,
            content: original.size,
            frame_reads: 0,
            refused: None,
            preview: Rc::default(),
            placed: CGRect::default(),
            parked_at: CGPoint::ZERO,
            min_width: None,
            ax_moves: None,
        })
    }

    fn kind(&self) -> Kind {
        let (bundle, name) = (self.bundle.clone(), self.app.clone());
        Kind::App { window: self.window_id, title: self.title.clone(), bundle, name }
    }

    /// Stops capture and puts the window back where we found it; forgets it once it is there.
    fn release(self) {
        let id = self.window_id;
        if self.give_back() {
            give_back::forget(id);
        }
    }

    /// As `release`, but the record stays: at a quit, for the guardian to check again once
    /// ottospace is gone. True when the window is back where the user can reach it.
    fn give_back(self) -> bool {
        let _ = self.stream.stop_capture();
        let back = recovery::put_back(&self.window, recovery::to_frame(self.original), &recovery::screens());
        if back.is_none() {
            eprintln!("window {}: not back on screen", self.window_id);
            event_log::event("give_back_failed", serde_json::json!({ "window": self.window_id }));
        }
        back.is_some()
    }

    /// Sizes the window to the pane (so the stream matches) and parks it on the off-screen sliver.
    /// With a `crop`, the window is that much taller and the stream shows only the part below it.
    fn park(&mut self, size: CGSize, scale: f64, crop: f64) {
        // On a display of the pane's scale, so the app draws the window at it.
        let spot = display::parking_spot(scale);
        let moves = (size != self.parked_size || crop != self.crop || spot != self.parked_at).then_some(self.ax_moves);
        self.ax_moving(moves.flatten(), false);
        // Only resize/reconfigure when the pane changed; redoing it on every park flickers.
        if size != self.parked_size || crop != self.crop {
            // Move first. Resized where it stood, macOS clamps the window to what fits above the
            // Dock there (a pane 818pt tall parked at 805pt), and the stream no longer matches.
            let _ = self.window.set_position(spot);
            let _ = self.window.set_size(CGSize::new(size.width, size.height + crop));
        }
        self.parked_size = size;
        self.crop = crop;
        self.show(scale);
        // A refused move (a busy app) is tried again at the next check.
        if self.window.set_position(spot).is_ok() {
            self.parked_at = spot;
        }
        self.placed = CGRect::default();
        self.ax_moving(moves.flatten(), true);
    }

    /// Around a move of a window whose app animates moves with its accessibility mode on: off
    /// before (`on` false), on again after. Nothing for any other window.
    fn ax_moving(&self, attribute: Option<ottospace_core::ax_mode::Attribute>, on: bool) {
        if let Some(attribute) = attribute {
            let _ = ottospace_mac::ax_mode::write(self.pid, attribute, on);
        }
    }

    /// Makes the stream show what the pane and the window share now: a window that refused the
    /// pane's size is cut off (larger) or leaves a gap (smaller), never scaled. Reads the window's
    /// real size, so it also follows an app that resized itself. One accessibility read; the
    /// stream is reconfigured only when the result changed. Returns the window's content size.
    fn show(&mut self, scale: f64) -> Option<CGSize> {
        let pane = to_cg(self.bounds.get().size);
        let frame = self.window_frame().filter(|_| pane.width >= 1.0)?;
        let content = CGSize::new(frame.size.width, frame.size.height - self.crop);
        let shown = CGSize::new(pane.width.min(content.width), pane.height.min(content.height));
        let asked = (shown, self.crop);
        // Live: the click rule and the mask follow the window; `resume` configures the stream.
        if self.paused.is_some() {
            (self.shown, self.shown_crop, self.content) = (shown, self.crop, content);
            return Some(content);
        }
        // Also on a new scale: ottospace moved to a display of another, and the old picture
        // would be drawn up (blurred) or down.
        if asked == (self.shown, self.shown_crop) && scale == self.shown_scale {
            self.content = content;
            // Back to what it shows: a refusal of another is asked again when it comes back.
            self.refused = None;
            return Some(content);
        }
        if self.refused == Some((shown, self.crop, scale)) {
            return Some(content);
        }
        let config = stream_config(shown, self.crop, scale);
        // Frames of another size are dropped, so expect the new one only once it is set.
        if self.stream.update_configuration(&config).is_ok() {
            self.latest.expect(&config);
            (self.shown, self.shown_crop, self.shown_scale) = (shown, self.crop, scale);
            self.content = content;
            self.refused = None;
        } else {
            // `shown` keeps describing what the stream still shows.
            self.refused = Some((shown, self.crop, scale));
            eprintln!("window {}: the stream refused {}×{}", self.window_id, shown.width, shown.height);
        }
        Some(content)
    }

    /// The window's real frame: a synchronous accessibility call, counted so a test can tell
    /// a read each check from a read each tick.
    fn window_frame(&mut self) -> Option<CGRect> {
        self.frame_reads += 1;
        self.window.frame()
    }

    /// Places the window over pane content `rect`, raised by `crop` so its title bar covers the header.
    fn place(&mut self, rect: CGRect, crop: f64) {
        let frame = raised(rect, crop);
        // Every call moves the window: a new rect, or one the app or the user moved away.
        let moves = self.ax_moves;
        self.ax_moving(moves, false);
        let _ = self.window.set_size(frame.size);
        let _ = self.window.set_position(frame.origin);
        self.ax_moving(moves, true);
        self.placed = rect;
        // Live shorter than parked (above the Dock while the window fills its display): the next
        // park sizes it again.
        if (rect.size, crop) != (self.parked_size, self.crop) {
            self.parked_size = CGSize::ZERO;
        }
    }

    /// Places the window over its pane and activates its app, on entering. The app may
    /// have resized its window since it was parked: a click is judged against what it covers now.
    fn bring_up(&mut self, keep: Option<ottospace_core::ax::Frame>, geo: &Geo) {
        let rect = geo.on_screen(self.bounds.get());
        let crop = self.crop_at(rect, geo.top_limit());
        self.place(pane_rect(rect, keep, true, crop), crop);
        self.window.raise();
        self.show(geo.scale);
    }

    /// Stops the stream while the window is live: the real window is on screen, and a captured
    /// one loses quick clicks.
    fn pause(&mut self) {
        if self.paused.is_some() {
            return;
        }
        match self.stream.stop_capture() {
            Ok(()) => self.paused = Some((self.shown, self.shown_crop)),
            Err(_) => event_log::event("stream_stop_failed", serde_json::json!({ "window": self.window_id })),
        }
    }

    /// Starts the stream again once the window is parked, configured for what the pane shows.
    /// A failed start stays paused, and the next park tries again.
    fn resume(&mut self, scale: f64) {
        let Some(streamed) = self.paused else { return };
        // Here, not in `pause`: a frame sent as the stream stopped may land after the stop.
        self.latest.old.store(true, Relaxed);
        if self.stream.start_capture().is_err() {
            return event_log::event("stream_start_failed", serde_json::json!({ "window": self.window_id }));
        }
        self.paused = None;
        // What the stream shows; `show` configures it for the pane now.
        (self.shown, self.shown_crop) = streamed;
        self.show(scale);
    }

    /// The crop for this window with its pane content at `rect`; see `titlebar::crop`.
    fn crop_at(&self, rect: CGRect, limit: f64) -> f64 {
        titlebar::crop(self.bar as f32, rect.origin.y as f32, limit as f32) as f64
    }

    fn frame(&self) -> Option<CVPixelBuffer> {
        self.latest.frame.lock().ok()?.frame.as_ref().map(|f| f.0.0.clone())
    }

    /// The frame held; and, when it shows another part of the window than the stream now does,
    /// where it is drawn and whether its top is cut.
    fn held(&self) -> Option<(CVPixelBuffer, Option<([f64; 4], bool)>)> {
        let held = self.latest.frame.lock().ok()?;
        let (Frame(buffer), shows) = held.frame.as_ref()?;
        let stale = hosting::stale_at(shows.size, shows.crop, held.asked.size, held.asked.crop);
        Some((buffer.clone(), stale.map(|at| (at, shows.crop > 0.0))))
    }
}

/// Icons and images, compiled into the binary.
struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if path == side_rail::HOME_ICON {
            // Drawn at a button's size: at its own, 1024 points, it would be scaled down roughly.
            let (whole, small) = (r#"width="1024" height="1024""#, r#"width="30" height="30""#);
            let icon = include_str!("../assets/icon.svg").replacen(whole, small, 1);
            return Ok(Some(icon.into_bytes().into()));
        }
        let bytes: Option<&'static [u8]> = match path {
            "icons/save-layout.svg" => Some(include_bytes!("../assets/icons/save-layout.svg")),
            "icons/tool-file.svg" => Some(include_bytes!("../assets/icons/tool-file.svg")),
            "icons/tool-read.svg" => Some(include_bytes!("../assets/icons/tool-read.svg")),
            "icons/tool-edit.svg" => Some(include_bytes!("../assets/icons/tool-edit.svg")),
            "icons/search.svg" => Some(include_bytes!("../assets/icons/search.svg")),
            "icons/tool-search.svg" => Some(include_bytes!("../assets/icons/tool-search.svg")),
            "icons/tool-shell.svg" => Some(include_bytes!("../assets/icons/tool-shell.svg")),
            "icons/tool-web.svg" => Some(include_bytes!("../assets/icons/tool-web.svg")),
            "icons/tool-mcp.svg" => Some(include_bytes!("../assets/icons/tool-mcp.svg")),
            "icons/tool-apps.svg" => Some(include_bytes!("../assets/icons/tool-apps.svg")),
            "icons/tool-agents.svg" => Some(include_bytes!("../assets/icons/tool-agents.svg")),
            "icons/tool-skills.svg" => Some(include_bytes!("../assets/icons/tool-skills.svg")),
            "icons/tool-memory.svg" => Some(include_bytes!("../assets/icons/tool-memory.svg")),
            "icons/tool-hooks.svg" => Some(include_bytes!("../assets/icons/tool-hooks.svg")),
            "icons/apps.svg" => Some(include_bytes!("../assets/icons/apps.svg")),
            "icons/city.svg" => Some(include_bytes!("../assets/icons/city.svg")),
            "icons/codicons/folder.svg" => Some(include_bytes!("../assets/icons/codicons/folder.svg")),
            "icons/codicons/folder-opened.svg" => Some(include_bytes!("../assets/icons/codicons/folder-opened.svg")),
            "icons/codicons/file.svg" => Some(include_bytes!("../assets/icons/codicons/file.svg")),
            "icons/codicons/markdown.svg" => Some(include_bytes!("../assets/icons/codicons/markdown.svg")),
            "icons/codicons/file-code.svg" => Some(include_bytes!("../assets/icons/codicons/file-code.svg")),
            "icons/codicons/file-media.svg" => Some(include_bytes!("../assets/icons/codicons/file-media.svg")),
            "icons/codicons/file-symlink-file.svg" => {
                Some(include_bytes!("../assets/icons/codicons/file-symlink-file.svg"))
            }
            "icons/codicons/chevron-right.svg" => Some(include_bytes!("../assets/icons/codicons/chevron-right.svg")),
            "icons/codicons/chevron-down.svg" => Some(include_bytes!("../assets/icons/codicons/chevron-down.svg")),
            "icons/robot.svg" => Some(include_bytes!("../assets/icons/robot.svg")),
            "icons/accessibility.svg" => Some(include_bytes!("../assets/icons/accessibility.svg")),
            "icons/home.svg" => Some(include_bytes!("../assets/icons/home.svg")),
            "icons/pen.svg" => Some(include_bytes!("../assets/icons/pen.svg")),
            "icons/workbook.svg" => Some(include_bytes!("../assets/icons/workbook.svg")),
            "icons/tasks.svg" => Some(include_bytes!("../assets/icons/tasks.svg")),
            "icons/branch-new.svg" => Some(include_bytes!("../assets/icons/branch-new.svg")),
            "icons/repos.svg" => Some(include_bytes!("../assets/icons/repos.svg")),
            "icons/pull-request.svg" => Some(include_bytes!("../assets/icons/pull-request.svg")),
            "icons/city-follow.svg" => Some(include_bytes!("../assets/icons/city-follow.svg")),
            "icons/city-reset.svg" => Some(include_bytes!("../assets/icons/city-reset.svg")),
            "icons/refresh.svg" => Some(include_bytes!("../assets/icons/refresh.svg")),
            "icons/stack.svg" => Some(include_bytes!("../assets/icons/stack.svg")),
            "icons/merged.svg" => Some(include_bytes!("../assets/icons/merged.svg")),
            "icons/layout.svg" => Some(include_bytes!("../assets/icons/layout.svg")),
            "icons/undo.svg" => Some(include_bytes!("../assets/icons/undo.svg")),
            "icons/projects.svg" => Some(include_bytes!("../assets/icons/projects.svg")),
            "icons/factories.svg" => Some(include_bytes!("../assets/icons/factories.svg")),
            "icons/routines.svg" => Some(include_bytes!("../assets/icons/routines.svg")),
            "icons/skills.svg" => Some(include_bytes!("../assets/icons/skills.svg")),
            "icons/history.svg" => Some(include_bytes!("../assets/icons/history.svg")),
            "icons/machines.svg" => Some(include_bytes!("../assets/icons/machines.svg")),
            "icons/agents.svg" => Some(include_bytes!("../assets/icons/agents.svg")),
            "icons/changes.svg" => Some(include_bytes!("../assets/icons/changes.svg")),
            "icons/calendar.svg" => Some(include_bytes!("../assets/icons/calendar.svg")),
            "icons/bell.svg" => Some(include_bytes!("../assets/icons/bell.svg")),
            "icons/coffee.svg" => Some(include_bytes!("../assets/icons/coffee.svg")),
            "icons/phone.svg" => Some(include_bytes!("../assets/icons/phone.svg")),
            "icons/phone-off.svg" => Some(include_bytes!("../assets/icons/phone-off.svg")),
            "icons/coffee-off.svg" => Some(include_bytes!("../assets/icons/coffee-off.svg")),
            "icons/folder.svg" => Some(include_bytes!("../assets/icons/folder.svg")),
            "icons/waveform.svg" => Some(include_bytes!("../assets/icons/waveform.svg")),
            "icons/split-right.svg" => Some(include_bytes!("../assets/icons/split-right.svg")),
            "icons/split-down.svg" => Some(include_bytes!("../assets/icons/split-down.svg")),
            "icons/plus.svg" => Some(include_bytes!("../assets/icons/plus.svg")),
            "icons/go.svg" => Some(include_bytes!("../assets/icons/go.svg")),
            "icons/fill-expand.svg" => Some(include_bytes!("../assets/icons/fill-expand.svg")),
            "icons/fill-collapse.svg" => Some(include_bytes!("../assets/icons/fill-collapse.svg")),
            "icons/pull-back.svg" => Some(include_bytes!("../assets/icons/pull-back.svg")),
            "icons/go-back.svg" => Some(include_bytes!("../assets/icons/go-back.svg")),
            "icons/go-forward.svg" => Some(include_bytes!("../assets/icons/go-forward.svg")),
            "icons/pin.svg" => Some(include_bytes!("../assets/icons/pin.svg")),
            "icons/dismiss.svg" => Some(include_bytes!("../assets/icons/dismiss.svg")),
            "icons/slide-left.svg" => Some(include_bytes!("../assets/icons/slide-left.svg")),
            "icons/slide-right.svg" => Some(include_bytes!("../assets/icons/slide-right.svg")),
            "icons/trash.svg" => Some(include_bytes!("../assets/icons/trash.svg")),
            "icons/fold-open.svg" => Some(include_bytes!("../assets/icons/fold-open.svg")),
            "icons/fold-closed.svg" => Some(include_bytes!("../assets/icons/fold-closed.svg")),
            "icons/run-immediate.svg" => Some(include_bytes!("../assets/icons/run-immediate.svg")),
            "icons/run-critical.svg" => Some(include_bytes!("../assets/icons/run-critical.svg")),
            "icons/run-unassessed.svg" => Some(include_bytes!("../assets/icons/run-unassessed.svg")),
            "icons/run-done.svg" => Some(include_bytes!("../assets/icons/run-done.svg")),
            "icons/runner-claude.svg" => Some(include_bytes!("../assets/icons/runner-claude.svg")),
            "icons/runner-codex.svg" => Some(include_bytes!("../assets/icons/runner-codex.svg")),
            "icons/os-mac.svg" => Some(include_bytes!("../assets/icons/os-mac.svg")),
            "icons/os-windows.svg" => Some(include_bytes!("../assets/icons/os-windows.svg")),
            "icons/os-linux.svg" => Some(include_bytes!("../assets/icons/os-linux.svg")),
            "icons/github.svg" => Some(include_bytes!("../assets/icons/github.svg")),
            "icons/bug.svg" => Some(include_bytes!("../assets/icons/bug.svg")),
            "icons/comment.svg" => Some(include_bytes!("../assets/icons/comment.svg")),
            "icons/flask.svg" => Some(include_bytes!("../assets/icons/flask.svg")),
            _ => None,
        };
        Ok(bytes.map(Into::into))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// What an agent needs to drive ottospace. Compiled in, so the guide matches the binary.
const SKILL_GUIDE: &str = include_str!("../skill/guide.md");
/// Every socket request and the state's fields: for `ottospace ctl`, not for an agent with the MCP tools.
const SOCKET_GUIDE: &str = include_str!("../skill/socket.md");
const SKILL_STUB: &str = include_str!("../skill/SKILL.md");

/// The return key's name (e.g. "F18") once it is registered. Unset: there is no return key.
static RETURN_KEY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// ⌘⌘ is listened for (`return_double_cmd`, Accessibility).
static DOUBLE_CMD: AtomicBool = AtomicBool::new(false);

/// Listens for ⌘⌘ unless `return_double_cmd` is false. What went wrong, for the status bar.
/// Never in a test run: a hosting one (`OTTOSPACE_HOST_ONLY`) would hear the user's keys.
fn listen_double_cmd() -> Option<String> {
    if config::get().settings.return_double_cmd == Some(false) || std::env::var_os("OTTOSPACE_E2E").is_some() {
        return None;
    }
    // In ottospace's own windows too, Accessibility or not.
    ottospace_mac::modifiers::listen_here();
    match ottospace_mac::modifiers::listen() {
        Ok(()) => DOUBLE_CMD.store(true, Relaxed),
        Err(err) => return Some(format!("⌘⌘ is off: {err}")),
    }
    None
}

/// The return key that works, as the status bar and ⌘/ name it: `F18`. None: none.
fn return_keys() -> Option<String> {
    RETURN_KEY.get().cloned()
}

/// Say anything's key, as ⌘/ names it: ⌘⌘ while it is listened for.
fn say_keys() -> Option<String> {
    DOUBLE_CMD.load(Relaxed).then(|| "⌘⌘".into())
}

/// The window while it fills its display, in Accessibility's coordinates.
#[derive(Clone, Copy)]
struct Filled {
    /// Its frame before.
    before: ottospace_core::ax::Frame,
    /// The frame the mode gave it.
    frame: ottospace_core::ax::Frame,
    /// What the menu bar and the Dock leave of the display when they show.
    visible: ottospace_core::ax::Frame,
    /// The window has been given `frame`: until then it is not looked at (`fill_holds`).
    set: bool,
    /// Where the window was as the mode was turned off, before the bars came back.
    left: Option<ottospace_core::ax::Frame>,
}

/// Height of the top bar (the native title strip, so all of it drags the window), and the width
/// it keeps clear on the left for the traffic lights.
const TOP_BAR: f32 = 40.;
/// The second row: the selected space's tabs.
const SPACE_TABS: f32 = 30.;
/// Height of the status bar, at the window's foot.
const STATUS_BAR: f32 = 24.;
/// Every word the status bar's mode says (`render_status`): its slot is as wide as the widest.
const MODE_WORDS: [&str; 5] = ["APP", "LIST", "SELECT", "COMMENT", "DESIGN"];
/// What the mode's slot says, dimmed, in normal mode.
const RESTING_MODE: &str = "NORMAL";
/// How narrow a space of the top row gets before the row clips, and how wide.
const MIN_SPACE: f32 = 72.;
/// The least the selected space has: its title.
const TITLED_SPACE: f32 = 150.;
/// `N tasks ▾` on the selected space's item, with its gap.
const TASKS_PILL: f32 = 72.;
const MAX_SPACE: f32 = 220.;
/// Narrower than this, a space not selected has no ×.
const NARROW_SPACE: f32 = 100.;
/// Home's house, over the welcome screen's heading.
const HOME_ICON: &str = "icons/home.svg";
/// Fill the Whole Display and zen buttons: off (arrows out), on (arrows in).
const FILL_ICONS: [&str; 2] = ["icons/fill-expand.svg", "icons/fill-collapse.svg"];
/// The bug button's icon, and its key (in its tooltip only).
const BUG_ICON: &str = "icons/bug.svg";
const BUG_KEY: &str = "cmd-ctrl-b";
/// A space drawn as its badge alone: its icon.
const BADGE_SPACE: f32 = 36.;
const TRAFFIC_LIGHTS: f32 = 80.;
/// The narrowest a tab shrinks to when the strip is full: a few letters of its title and its ×.
const MIN_TAB: f32 = 80.;
/// The left rail's width.
const RAIL: f32 = 56.;
/// Height of every rail cell (left and right).
const RAIL_CELL: f32 = 40.;
/// The line over the left rail's foot, with its room above and below.
const RAIL_DIVIDER: f32 = 17.;
/// The drawer is never narrower than this, unless the window is.
const MIN_DRAWER: f32 = ottospace_core::talk::MIN_WIDTH;
/// What a drag of the sidebar's right edge carries.
struct DraggedSidebarEdge;
/// Height of a pane's header (label and close button).
const PANE_HEADER: f32 = 28.;
/// The least width a pane header keeps for its tag and title, e.g. `APP Calc…`.
const HEADER_TITLE_MIN: f32 = 72.;
/// A pane narrower than this has a narrow header: its title keeps `HEADER_NARROW_TITLE_MIN` (icon
/// and a few letters) and the robot only its glyph, so ⋯ and × stay in (e.g. 164 pt: 40 + 21 + 32 + gaps).
const HEADER_NARROW: f32 = 240.;
const HEADER_NARROW_TITLE_MIN: f32 = 40.;
/// A diff's header narrower than this has no Before and After: `gb` still turns it.
const HEADER_SIDES: f32 = 340.;

/// A breadcrumb's letter, about: enough to say what fits.
const CRUMB_CHAR: f32 = 6.2;

/// A press on a header that moved: a drag of its pane, not a click.
fn dragged(e: &ClickEvent) -> bool {
    matches!(e, ClickEvent::Mouse(m) if (m.up.position - m.down.position).magnitude() > 2.)
}

/// Top-bar buttons: the name in the control's id (`top:split_right`), icon, tooltip, split
/// direction. No + for a tab, only ⌘T: two +s (workspace, tab) confused the owner.
const SPLITS: [(&str, &str, &str, Axis); 2] = [
    ("split_right", "icons/split-right.svg", "Split right…  ⌘E", Axis::Right),
    ("split_down", "icons/split-down.svg", "Split down…  ⌘⇧E", Axis::Down),
];

/// ⌘N, as sneak mode shows it on a control that starts a new task.
pub(crate) fn new_task_key(cx: &App) -> Option<Shortcut> {
    commands::key_of(&cx.key_bindings().borrow(), ottospace_core::commands::Command::NewTask).map(Shortcut::Key)
}

/// A numbered family's key for `n` (1–9), e.g. `⌘⌃2`: as the key reference writes it.
fn number_key(binding: Binding, n: usize) -> Option<Shortcut> {
    let keys = binding.keys()?.strip_suffix("1–9")?;
    (1..=9).contains(&n).then(|| Shortcut::Key(format!("{keys}{n}")))
}

/// A rail cell's control id: `rail:tasks`.
pub(crate) fn rail_id(label: &str) -> String {
    format!("rail:{}", label.to_lowercase())
}

/// Rail sections in order, with their icon and label.
const SECTIONS: [(Section, &str, &str); 11] = [
    (Section::Repos, "icons/repos.svg", "Repos"),
    (Section::Projects, "icons/projects.svg", "Projects"),
    (Section::Tasks, "icons/tasks.svg", "Tasks"),
    (Section::Agents, "icons/agents.svg", "Agents"),
    (Section::Routines, "icons/routines.svg", "Routines"),
    (Section::Factories, "icons/factories.svg", "Factories"),
    (Section::Apps, "icons/apps.svg", "Apps"),
    (Section::Calendar, "icons/calendar.svg", "Calendar"),
    (Section::Changes, "icons/changes.svg", "Changes"),
    (Section::History, "icons/history.svg", "History"),
    (Section::Machines, "icons/machines.svg", "Machines"),
];

/// A small label shown when the pointer rests on a rail icon.
struct Tooltip(SharedString);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        ui::tooltip(self.0.clone(), ui::Tip::Hint)
    }
}

/// A pane on its way to another place: the value a drag of its header carries.
struct DraggedPane(PaneId);

/// A tab on its way to another place on the bar, or into another task's group.
struct DraggedTab(u32);

/// What follows the pointer during a pane drag: the pane's label. `offset`: where in the header
/// the drag began, as GPUI draws the view that far up and left of the pointer.
struct DragChip {
    label: SharedString,
    offset: gpui::Point<Pixels>,
}

impl Render for DragChip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let chip = ui::tooltip(self.label.clone(), ui::Tip::Drag);
        div().pl(self.offset.x + px(8.)).pt(self.offset.y + px(8.)).child(chip)
    }
}

/// A drawn part the state gives a rect for, so a pointer can be aimed at it: a pane's header,
/// its ×, the tab at a place on the bar.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Mark {
    /// A waiting agent's card in a city (`city_card`).
    CityCard,
    Header(PaneId),
    Close(PaneId),
    Tab(usize),
    /// A space of the top row, by its place there.
    Space(usize),
    /// A repository's name in the Repos section, by its place in `model.repos`.
    Repo(usize),
    /// A checkout's row in the Repos section, by its place in the list.
    Checkout(usize),
    /// A project's row in the Projects section, by its place in the list.
    Project(usize),
    /// A row of the Routines section, by its place in the list.
    Routine(usize),
    /// A row of the Factories section, by its place in the list.
    Factory(usize),
    /// A row of the Apps section, by its place in the list.
    Applet(usize),
    /// A line of a section `config.ts` gave, by its place in the list.
    Own(usize),
    /// A row of the History section, by its place in the list.
    Past(usize),
    /// History's look's token strip: the state's `history_usage.rect`.
    HistoryUsage,
    /// A row of the Agents section, a persona's or a task's, by its place in the list.
    AgentRow(usize),
    /// A row of the Changes section, by its place in the list.
    Change(usize),
    /// The left column's title strip, and the open section's header.
    Strip,
    BarHeader,
    /// A section's rail cell's needs-you dot.
    SectionDot(Section),
    /// The meeting timeline's band, its workday marks (0 start, 1 end), now's tick, its n-th block,
    /// and the marker of blocks before (0) or after (1) it.
    Band,
    BandEdge(usize),
    BandNow,
    BandBlock(usize),
    BandOut(usize),
    /// The Calendar section's all-day line, its first row and its fetch's line.
    CalendarAllDay,
    CalendarFirstRow,
    CalendarFetch,
    /// The Calendar section's day: the view, the scroll it is in, its n-th block and pressed free
    /// band, now's line and its time.
    DayView,
    DayViewport,
    DayBlock(usize),
    DayGap(usize),
    DayNow,
    DayNowLabel,
    /// The status bar, its mode's block or resting NORMAL, and its place, meeting and agents segments.
    Status,
    StatusMode,
    StatusResting,
    StatusPlace,
    StatusLanguage,
    StatusMeeting,
    StatusAgents,
    StatusUsage,
    /// An item of `config.ts`, by its place in the file.
    StatusItem(usize),
    StatusLimits,
    /// The toast's stack, and each card, its × and what it offers, by place from the top.
    Toast,
    ToastCard(usize),
    ToastClose(usize),
    ToastOffer(usize),
    ToastNewTask(usize),
    ToastDispatch(usize),
    /// The key reference's `Known · n`.
    KeysKnown,
    /// A draft's row of the quit question, by its place in `Confirm::unsent`.
    QuitRow(usize),
    /// A question's buttons: its way out (0), its yes (1), its × (2).
    ConfirmButton(u8),
    /// A side overlay: the sidebar's (true, also pinned beside the panes) or the drawer's.
    Overlay(bool),
    /// The new-task box centred over the panes.
    CentredBox,
    /// A viewer's first marked line: a test run's `marked_rect`.
    ViewerMarked(PaneId),
    /// The language server's hover: a test run's `language.rect`.
    LanguageHover,
    LanguageHint,
    /// A viewer's caret: a test run's `caret_rect`.
    ViewerCaret(PaneId),
    /// Where it is drawn this frame, and its trail's span: a test run's
    /// `drawn_caret_rect` and `trail_rect`.
    ViewerDrawn(PaneId),
    ViewerTrail(PaneId),
    /// The glow at the edge past which a viewer's caret was scrolled: a test run's `caret_glow_rect`.
    ViewerGlow(PaneId),
    /// A viewer's conflict foot's Keep mine (0), Take theirs (1), Show diff (2): a test run's
    /// `viewers[n].conflict_rects`.
    Conflict(PaneId, u8),
    /// A waiting program's foot over its file: Done (0), Cancel (1): a test run's `viewers[n].program_rects`.
    ProgramEdit(PaneId, u8),
    /// The gutter's + on a viewer's caret line (`diff_comments`): a test run's `plus_rect`.
    ViewerPlus(PaneId),
    /// The comment tray's Send (0), × (1) and Undo (2): a test run's `viewers[n].tray`.
    CommentTray(u8),
    /// A thread's foot in focus: Reply, Collapse, Close; typed, Agent and Note; and all of that foot.
    ThreadFoot(u8),
    ThreadTyped,
    /// A folded thread's chip.
    ThreadChip(u32),
    /// An offer chip's words, by pane, their tooltip, and a listed offer's picture by window: a
    /// test run's `offer_rects`.
    OfferWords(PaneId),
    OfferTip,
    OfferThumb(u32),
    /// Dictation (`dictate.rs`): its target's ring, the strip in the box, the status bar's line.
    DictateRing,
    DictateStrip,
    StatusDictation,
    /// The command card over a terminal.
    DictateCard,
    /// Ask's card (`ask_panel.rs`).
    AskPanel,
    /// Its pill's ×.
    AskPillClose,
}

type Marks = Rc<RefCell<HashMap<Mark, Bounds<Pixels>>>>;

/// An invisible child that fills its parent and records where it is drawn.
fn mark(marks: &Marks, key: Mark) -> impl IntoElement + use<> {
    let marks = marks.clone();
    let note = move |bounds, _: &mut Window, _: &mut App| {
        marks.borrow_mut().insert(key, bounds);
    };
    canvas(note, |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// As `mark`, only the part that shows: a tab scrolled out of its row is not noted.
fn shown_mark(marks: &Marks, key: Mark) -> impl IntoElement + use<> {
    let marks = marks.clone();
    let note = move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
        let shown = bounds.intersect(&window.content_mask().bounds);
        if shown.size.width > px(1.) && shown.size.height > px(1.) {
            marks.borrow_mut().insert(key, shown);
        }
    };
    canvas(note, |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// The controls drawn in the title bar, where a press is theirs: `title`, the header's title too.
fn bar_controls(controls: &sneak::Controls, chip_line: Option<Bounds<Pixels>>, title: bool) -> Vec<Bounds<Pixels>> {
    let drawn = controls.drawn_with("").into_iter().filter(|(id, _)| title || !id.starts_with("space:"));
    let drawn = drawn.map(|(_, b)| b).chain(chip_line).filter(|b| b.top() < px(TOP_BAR));
    // Two points round each: its border, and the gap to the next button.
    drawn.map(|b| b.dilate(px(2.))).collect()
}

/// `[x, y, w, h]` in window points.
pub(crate) fn rect(b: Bounds<Pixels>) -> [f32; 4] {
    [b.origin.x.into(), b.origin.y.into(), b.size.width.into(), b.size.height.into()]
}

actions!(
    ottospace,
    [
        SplitRight,
        SplitDown,
        PickPane,
        ClosePane,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        FocusNext,
        FocusPrev,
        ZoomWindow,
        FillDisplay,
        Zen,
        NewTab,
        NextTab,
        PrevTab,
        CloseTab,
        ShowKeys,
        AxOverlay
    ]
);
// The picker for a pane below the focused one.
actions!(ottospace, [PickPaneDown]);
// The top row: the next or previous space, and hiding the selected one.
actions!(ottospace, [HideSpace, GoHome, GoBack, GoForward, NextChat, PrevChat]);
// Pane arrangement.
actions!(
    ottospace,
    [ResizeLeft, ResizeRight, ResizeUp, ResizeDown, SwapLeft, SwapRight, SwapUp, SwapDown, Equalize, FitPane]
);
// Terminal selection.
// The Edit menu items for a text field.
actions!(ottospace, [Cut, SelectAll, Undo, Redo]);
actions!(ottospace, [CopySelection, PasteText, VisualMode, ListMode, SneakMode, NewTask, NextTask]);
actions!(ottospace, [CopyAsked, CopyAskedAlways]);
// The quick note box.
actions!(ottospace, [QuickNote, NewIdea, NewIdeaBelow, NewIdeaWorkspace, NewProject, NewTodo]);
// The repository of the focused pane's folder, to the Repos list.
actions!(ottospace, [AddToRepos]);
// Every worktree ready to delete, asked once (`Action::WorktreesDelete`).
actions!(ottospace, [DeleteDoneWorktrees]);
// The next start is empty: the layout is not kept this run.
actions!(ottospace, [StartFresh]);
// What the capture key does, from the menu.
actions!(ottospace, [CapturePane]);
// The bug button's key: report a bug in ottospace, while `developer.ottospace_repo` is set.
actions!(ottospace, [ReportBug]);
// The right drawer: the keyboard in or out, closed or open, the task's workspace, its dial.
actions!(
    ottospace,
    [TalkFocus, TalkToggle, TalkWide, SidebarToggle, SidebarPin, TalkGo, StopAgent, EditMessage, DialToggle]
);
// ⌘L on a web page: its address.
actions!(ottospace, [AddressKey]);
// A tab of no task, and the tab on show taken out of its task or moved to another.
actions!(ottospace, [MoveTabToTask]);
// App menu.
actions!(ottospace, [Quit, Hide, About]);

/// Every key binding: the menus show these keys.
fn keymap() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-d", SplitRight, None),
        KeyBinding::new("cmd-shift-d", SplitDown, None),
        KeyBinding::new("cmd-e", PickPane, None),
        KeyBinding::new("cmd-shift-e", PickPaneDown, None),
        KeyBinding::new("cmd-/", ShowKeys, None),
        KeyBinding::new("cmd-shift-p", commands::CommandPalette, None),
        KeyBinding::new("cmd-p", commands::GoToPlace, None),
        KeyBinding::new("cmd-o", commands::FileExplorer, None),
        KeyBinding::new("cmd-shift-o", commands::FileExplorerBelow, None),
        KeyBinding::new("cmd-,", commands::EditSettings, None),
        KeyBinding::new("cmd-w", ClosePane, None),
        KeyBinding::new("cmd-alt-left", FocusLeft, None),
        KeyBinding::new("cmd-alt-right", FocusRight, None),
        KeyBinding::new("cmd-alt-up", FocusUp, None),
        KeyBinding::new("cmd-alt-down", FocusDown, None),
        // The same moves on the home row, and a cycle through every pane.
        KeyBinding::new("cmd-alt-h", FocusLeft, None),
        KeyBinding::new("cmd-alt-l", FocusRight, None),
        KeyBinding::new("cmd-alt-k", FocusUp, None),
        KeyBinding::new("cmd-alt-j", FocusDown, None),
        KeyBinding::new("cmd-]", FocusNext, None),
        KeyBinding::new("cmd-[", FocusPrev, None),
        // Resize the focused pane's split, and even all splits out.
        KeyBinding::new("cmd-shift-alt-left", ResizeLeft, None),
        KeyBinding::new("cmd-shift-alt-right", ResizeRight, None),
        KeyBinding::new("cmd-shift-alt-up", ResizeUp, None),
        KeyBinding::new("cmd-shift-alt-down", ResizeDown, None),
        KeyBinding::new("cmd-shift-alt-h", ResizeLeft, None),
        KeyBinding::new("cmd-shift-alt-l", ResizeRight, None),
        KeyBinding::new("cmd-shift-alt-k", ResizeUp, None),
        KeyBinding::new("cmd-shift-alt-j", ResizeDown, None),
        KeyBinding::new("cmd-ctrl-=", Equalize, None),
        KeyBinding::new("cmd-ctrl-0", FitPane, None),
        // Swap the focused pane with its neighbour. ⌘⇧⌥1..9 move it to a tab (`key_down`).
        KeyBinding::new("cmd-ctrl-left", SwapLeft, None),
        KeyBinding::new("cmd-ctrl-right", SwapRight, None),
        KeyBinding::new("cmd-ctrl-up", SwapUp, None),
        KeyBinding::new("cmd-ctrl-down", SwapDown, None),
        KeyBinding::new("cmd-ctrl-h", SwapLeft, None),
        KeyBinding::new("cmd-ctrl-l", SwapRight, None),
        KeyBinding::new("cmd-ctrl-k", SwapUp, None),
        KeyBinding::new("cmd-ctrl-j", SwapDown, None),
        // The Mac's Enter Full Screen key, free: native full screen is off (`zoom_instead_of_fullscreen`).
        KeyBinding::new("cmd-ctrl-f", FillDisplay, None),
        KeyBinding::new("cmd-shift-enter", Zen, None),
        // Every tab at once, and back in (`zoom_out`): ⌘⇧\, which GPUI reads as the shifted `|`.
        KeyBinding::new("cmd-|", zoom::ZoomToggle, None),
        // Zoomed out: the canvas nearer, farther, every tile (`zoom::canvas_key`).
        KeyBinding::new("cmd-=", zoom::CanvasNearer, None),
        KeyBinding::new("cmd--", zoom::CanvasFarther, None),
        KeyBinding::new("cmd-0", zoom::CanvasFit, None),
        // Debug: outline the focused app pane's accessibility tree.
        KeyBinding::new("cmd-ctrl-a", AxOverlay, None),
        // The bug button's, while it shows; shown in its tooltip only.
        KeyBinding::new(BUG_KEY, ReportBug, None),
        // Tabs. ⌘1..⌘9 select one (handled in `key_down`).
        KeyBinding::new("cmd-t", NewTab, None),
        KeyBinding::new("cmd-}", NextTab, None),
        // The top row: ⌘⌃1..⌘⌃9 select a space (`key_down`).
        KeyBinding::new("ctrl--", GoBack, None),
        // The first is the one shown. ⌃⇧= and ⌃⇧-: macOS reports the shifted keys, `+` and `_`.
        KeyBinding::new("ctrl-=", GoForward, None),
        KeyBinding::new("ctrl-+", GoForward, None),
        KeyBinding::new("ctrl-_", GoForward, None),
        KeyBinding::new("cmd-alt-]", NextChat, None),
        KeyBinding::new("cmd-alt-[", PrevChat, None),
        KeyBinding::new("cmd-ctrl-w", HideSpace, None),
        KeyBinding::new("cmd-{", PrevTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PrevTab, None),
        KeyBinding::new("cmd-shift-w", CloseTab, None),
        // Terminal selection. ⌘C never sends ^C: that is ⌃C.
        KeyBinding::new("cmd-c", CopySelection, None),
        KeyBinding::new("cmd-v", PasteText, None),
        // A text field takes these keys itself; bound so the Edit menu shows them.
        KeyBinding::new("cmd-x", Cut, None),
        KeyBinding::new("cmd-a", SelectAll, None),
        KeyBinding::new("cmd-z", Undo, None),
        KeyBinding::new("cmd-shift-z", Redo, None),
        KeyBinding::new("cmd-shift-c", VisualMode, None),
        // A program's ask to copy, in the terminal the user is in (`copy_ask`): its pill shows them.
        KeyBinding::new("cmd-alt-c", CopyAsked, None),
        KeyBinding::new("cmd-alt-shift-c", CopyAskedAlways, None),
        KeyBinding::new("cmd-ctrl-e", ListMode, None),
        // The first is the one the menu shows.
        KeyBinding::new(sneak::KEYS[0], SneakMode, None),
        KeyBinding::new(sneak::KEYS[1], SneakMode, None),
        KeyBinding::new("cmd-n", NewTask, None),
        KeyBinding::new("cmd-j", NextTask, None),
        KeyBinding::new("cmd-shift-n", QuickNote, None),
        KeyBinding::new("cmd-i", NewIdea, None),
        KeyBinding::new("cmd-shift-i", NewIdeaBelow, None),
        KeyBinding::new("cmd-ctrl-i", NewIdeaWorkspace, None),
        KeyBinding::new("cmd-l", TalkFocus, None),
        // Bound last, so asked first: a focused page's address, else `TalkFocus` (whose key the menu shows).
        KeyBinding::new("cmd-l", AddressKey, None),
        KeyBinding::new("cmd-shift-r", TalkToggle, None),
        KeyBinding::new("cmd-alt-r", TalkWide, None),
        KeyBinding::new("cmd-shift-l", SidebarToggle, None),
        KeyBinding::new(crate::side_rail::CHANGES_KEY, crate::commands::ShowChanges, None),
        KeyBinding::new(crate::side_rail::CODE_KEY, crate::commands::ShowCode, None),
        KeyBinding::new("cmd-ctrl-o", crate::commands::MovePane, None),
        KeyBinding::new("cmd-enter", TalkGo, None),
        KeyBinding::new("cmd-shift-a", DialToggle, None),
        KeyBinding::new("cmd-ctrl-t", listen::Transcribe, None),
        KeyBinding::new("cmd-ctrl-v", agent_mode::AgentMenuKey, None),
        // A web page right or below (`web_panes`).
        KeyBinding::new("cmd-b", crate::commands::NewWebPage, None),
        KeyBinding::new("cmd-shift-b", crate::commands::NewWebPageBelow, None),
        // The page's DevTools right or below: Chrome's ⌥⌘I.
        KeyBinding::new("cmd-alt-i", crate::commands::WebTools, None),
        KeyBinding::new("cmd-alt-shift-i", crate::commands::WebToolsBelow, None),
        KeyBinding::new("cmd-h", Hide, None),
        // Asks first while a terminal runs (`ask_quit`): ⌘Q sits next to ⌘W.
        KeyBinding::new("cmd-q", Quit, None),
    ]
}

/// What a socket call, or an agent on a worker, files once its tags are read.
enum Filing {
    /// `task_new`: the line the reader was asked about. `open`: also show the task's tabs. `by`:
    /// the task whose agent sent it. `suggest`: its `machine`, checked once read, a chip on it.
    Line { open: bool, body: Option<String>, by: Option<TaskId>, suggest: Option<String> },
    /// `task_add`: its `agent` and `skills` are checked against the names read.
    Task { title: String, priority: u8, state: State, tab: Option<u32>, assign: Assign },
}

/// A heading's name in a control's id and on the socket: `needs_you`, `open`, ...
fn heading_name(heading: Heading) -> String {
    serde_json::json!(heading).as_str().unwrap_or_default().to_string()
}

struct Workspace {
    model: Model,
    /// Shell half of each app pane.
    hosted: HashMap<PaneId, Hosted>,
    /// Shell half of each terminal pane.
    terminals: HashMap<PaneId, Terminal>,
    /// Each file viewer's file as read and drawn (`viewer`), by pane.
    viewers: HashMap<PaneId, viewer::FileView>,
    /// The user's language servers (`language`).
    languages: language::Languages,
    /// The user's `config.ts` as last read, and its runs (`config_ts`).
    config_ts: config_ts::ConfigTs,
    /// The section of `config.ts` that was open at the last look.
    own_open: Option<Section>,
    /// Saves being written (`editing`): the file (real path), its save's id, and what the write did.
    saves: Vec<(String, u64, std::sync::mpsc::Receiver<ottospace_core::caret::Saved>)>,
    /// Programs waiting for the user to edit a file, and the last one's ticket (`program_edit`).
    program_waits: Vec<program_edit::Waiting>,
    program_tickets: u64,
    /// Each web pane's page (`web`), Chromium started on the first.
    web: web::Pages,
    /// `quit_work` ran.
    quit_done: bool,
    /// The quit question on show is a Relaunch's.
    relaunch: bool,
    /// The quit agreed to was a Relaunch: the app opens again (`opens_again`).
    reopens: bool,
    /// "File…" choices that would have shown the open panel: a test run shows none.
    file_prompts: u32,
    /// Frames a picture's animation moved on to: none at rest, off show, paused or under Reduce Motion.
    picture_frames: u64,
    /// Frames the editor's glides and eased scrolls asked for (`viewer::Motion`).
    editor_frames: Rc<Cell<u64>>,
    /// Frames of pictures whose viewer went: out of GPUI's atlas at the next tick.
    retired_pictures: Vec<std::sync::Arc<gpui::RenderImage>>,
    /// Each diff being read again (`viewer::diff_again`), as it was.
    diffs_held: std::collections::HashMap<PaneId, viewer::HeldDiff>,
    /// How wide each stack strip was last drawn, by its control: what fits on its row.
    strips_wide: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, f32>>>,
    /// Lines to be at the top of their views once their new rows are taken.
    lines_held: Vec<(PaneId, u32)>,
    /// Windows the picker's second step asked to host (`Effect::HostPicked`).
    window_picks: u32,
    /// How often "New window" asked by each kind of recipe (`Effect::NewWindow`): open, tell, the
    /// "New Window" menu item.
    new_window_asks: [u32; 3],
    /// The app "New window" waits for, with the windows it had before.
    asked: Option<pick::Asked>,
    /// Each terminal's header, read from its processes a few times a second: `app-api · cargo test`.
    titles: HashMap<PaneId, String>,
    /// The right drawer: each task's agent, and where its conversation was drawn.
    drawer: talk::Drawer,
    /// One terminal character cell.
    cell: Size<Pixels>,
    /// The window's display scale, as last drawn: where a terminal's grid starts (`terminal::grid_origin`).
    scale: f32,
    /// The terminal pane a mouse drag is selecting in.
    dragging: Option<PaneId>,
    /// The terminal whose program got a press, the button, and the cell last reported.
    reporting: Option<(PaneId, Button, CellPoint)>,
    /// The terminal cell the pointer was last over: a move without a button is reported once a cell.
    hovered: Option<(PaneId, usize, usize)>,
    /// While ⌘ is held, the terminal cell under the pointer: a link on it is underlined (one
    /// printed there later too: the grid is read as drawn).
    link_hover: Option<(PaneId, CellPoint)>,
    /// The terminal whose program was last told it has the focus (`Model::focus_terminal`).
    focus_told: Option<PaneId>,
    /// During a pane drag: the pane under the pointer and the zone of it a drop would land on.
    drop_at: Option<(PaneId, Zone)>,
    /// The divider the button went down on, until it comes up.
    divider: Option<divider::Hold>,
    /// Where the button went down on a Workspaces row or a top-row space: a drag starts past a few points.
    reorder_from: Option<gpui::Point<Pixels>>,
    /// A press on the top row's spaces never moves the window, as last drawn (`bar_controls`).
    title_held: Cell<bool>,
    /// The last first press was on a control of the title bar: Fill moves from under its second (`bar_press`).
    bar_held: bool,
    /// Double-clicks of `mouse` requests that would zoom the window (`counts.bar_zooms`, test runs).
    bar_zooms: u64,
    /// The room the item a reorder drag carries took, as last drawn (a space's width, a row's
    /// height and gap): its row or list keeps it while it is not drawn.
    reorder_room: f32,
    /// A `mouse` request holds the button down: a move before its release is a drag.
    held: bool,
    /// Releases a button no request came back for. Replaced, so stopped, by each `mouse` request.
    abandoned: Option<gpui::Task<()>>,
    /// The pointer event in hand came from a `mouse` or `drag` request, not from the user.
    injected: bool,
    /// A launched app's window is being looked for, some time after the click that started it.
    launched_later: bool,
    /// Where headers, their × and tabs were last drawn.
    marks: Marks,
    /// Where every copy goes and every paste comes from: a stand-in in an E2E run.
    clipboard: clipboard::Clipboard,
    /// The text read at ⌘V and its pane, until `Effect::Paste` sends it.
    pasting: Option<(PaneId, String)>,
    /// Reduce motion, as read at the last copy or paste: the pulse holds still.
    clip_reduced: bool,
    /// Frames a copy's or paste's pulse asked for (`counts.clip_frames`, test runs).
    clip_frames: u64,
    /// Where the pointer is while a selection drag is held: past an edge, the terminal scrolls.
    drag_at: Option<gpui::Point<Pixels>>,
    /// The open text field as last drawn: the new-task line, and a note's and the picker's own.
    field: field::Shared,
    /// What an ⌥-click would reference in the new-task box: outlined while ⌥ is held over it.
    pointing: Option<Bounds<Pixels>>,
    /// Where the pointer last was: ⌥ pressed with it still outlines what is there.
    hover_at: gpui::Point<Pixels>,
    note_field: field::Shared,
    /// The bug report's comment being typed.
    bug_field: field::Shared,
    /// The window as frozen for the bug report.
    bug_shot: Option<bug::Frozen>,
    /// A report's picture is being taken: a second press takes none.
    bug_pending: bool,
    /// Comment mode's panels and the window under the pointer (`comment.rs`).
    comments: comment::Comments,
    picker_field: field::Shared,
    inline_field: field::Shared,
    inspector_field: field::Shared,
    slot_field: field::Shared,
    btw_field: field::Shared,
    /// What is held of each capture the box holds, by its number.
    shots: HashMap<u32, collect::Shot>,
    /// Where the picture being annotated was last drawn.
    annotate_at: Rc<Cell<Bounds<Pixels>>>,
    /// Briefs of tasks, as added in this run or read from their folders.
    briefs: HashMap<TaskId, collect::Shown>,
    /// The folders whose brief could not be read: not tried again in this run.
    no_brief: std::collections::HashSet<String>,
    /// Pictures asked for and not taken yet, and the terminals whose visual cursor goes after one.
    pending: Vec<collect::Pending>,
    visual_after: Vec<PaneId>,
    /// A global key that could not be registered, for the toast.
    key_notice: Option<String>,
    /// A test run's recording of its own window (`record_start`).
    recording: Option<record::Recording>,
    /// A test run's ear on the canary's sound (`audio_probe_start`).
    audio_probe: Option<listen_live::Probe>,
    /// Each pane's body bounds in window coordinates, recorded during prepaint.
    cells: HashMap<PaneId, Rc<Cell<Bounds<Pixels>>>>,
    /// Each pane's bounds inside its border, for e2e to check the live window's gap.
    frames: HashMap<PaneId, Rc<Cell<Bounds<Pixels>>>>,
    /// How often the workspace was rendered, and the count at the last dispatch: pane bounds
    /// are of the current layout only once it was rendered after that.
    renders: u64,
    dispatched_at: u64,
    /// Actions dispatched, and how many of them the last frame drew. Test runs hold a reply with
    /// the state until a frame has drawn what its request did (`answer`).
    seq: u64,
    drawn_seq: u64,
    settles: bool,
    /// Replies waiting for that frame: (since when, where the reply goes).
    settling: Vec<(Instant, Sender<String>, Caller, Option<Notice>)>,
    /// Time building the pinned or overlay sidebar this frame.
    sidebar_build: Cell<(Option<Section>, u64)>,
    /// Frames that stopped coming (`stall`), and how often GPUI was kicked to draw again.
    stall: stall::Stall,
    /// The window as it was before the user resized it (`resized`).
    resizes: stall::Resizes,
    /// When our view last rendered, for `resized`.
    rendered_at: Option<Instant>,
    /// The window's origin and size at the last bounds change: a move is a mend too (`freeze`).
    origin: Option<(f32, f32, f32, f32)>,
    redraws: u64,
    /// Where ⌘⌘ has got to, and the double taps heard (`counts.double_cmds`).
    cmd_taps: ottospace_core::double_cmd::Taps,
    double_cmds: u64,
    /// The pages opened again by themselves (`pages_lost`; `counts.page_reopens`).
    page_reopens: u64,
    /// Stay awake's power assertions (`awake`), the hold they make, and in a test run the holds made (`counts.awake_holds`).
    awake: ottospace_mac::power::Keeper,
    awake_held: ottospace_core::awake::Hold,
    awake_holds: u64,
    /// The Curtain's asks of macOS and their answers.
    curtain: curtain::Answers,
    /// The audits the last sweep found over (`sweep_audits`).
    audits_over: BTreeSet<String>,
    /// The steps' pages open (`steps_tell`).
    steps: audit::Pages,
    /// Stalls in a row, so a locked screen does not fill the log.
    stall_log: event_log::Streak,
    /// A ⌘ shortcut on its way through GPUI, logged once it is taken (`key_arrived`).
    key_pending: Option<serde_json::Value>,
    /// Only the terminal we typed into may spend this key's early draw.
    echo_draw: Option<(PaneId, Instant)>,
    /// The display the window was last on, by number, for the log.
    on_display: Option<u32>,
    /// Whether macOS last said the window shows, and whether it had the keyboard, for the log.
    window_seen: Option<(bool, bool)>,
    /// Hidden waits in a row (`stall::Verdict::HiddenWait`), so a busy hidden window does not fill the log.
    hidden_log: event_log::Streak,
    /// The displays last told to the core, and the main window's (`watch_displays`).
    displays_told: Option<(Vec<ottospace_core::model::displays::Display>, Option<String>)>,
    /// When the displays last changed: a display new since waits for 1 s of quiet.
    displays_changed: Option<Instant>,
    /// The main window's display, by number, as last told.
    displays_on: Option<u32>,
    /// A test run's made-up displays stand for the real ones (`displays_set`).
    displays_made_up: bool,
    /// The window ottospace started with: the main one.
    main_window: gpui::AnyWindowHandle,
    /// A terminal's or hosted window's output asked for a frame not drawn yet: a stall too.
    output: bool,
    /// What the home screen last drew, and the lattice lines kept between frames.
    home: home::Shared,
    /// ottospace's own controls as last painted: what sneak mode labels.
    controls: sneak::Controls,
    /// Where the agent chip's line was last painted; none while it is the badge alone.
    chip_line: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The left rail's room in cells under its divider, as last laid out (`Action::RailRoom`).
    rail_cells: Rc<Cell<Option<usize>>>,
    /// The working lines' sweep (`ui::shimmer`): frames while one is drawn.
    sweep: ui::Sweep,
    /// The waiting dots' breath: frames while one is drawn.
    breath: ui::Sweep,
    /// The seal of the user's Done, while it plays.
    seals: seal::Seals,
    /// The ghost cursors' frames and wake.
    ghosts: ghost::Ghosts,
    /// The centred new-task box leaving: its ghost while it plays.
    fly: fly::Fly,
    /// The side overlays' slides in.
    slides: overlays::Slides,
    all_clear: all_clear::AllClear,
    pane_slide: pane_slide::PaneSlide,
    /// Zoomed out: the tiles' zoom and where it drew them (`zoom_out`).
    zooming: zoom::Zooming,
    /// The key that ended sneak mode is still down: its repeats are typed nowhere.
    sneak_spent: bool,
    /// The key that left the overview is still down: its repeats are typed nowhere.
    zoom_spent: bool,
    /// The key that worked the command card is held: its repeats go nowhere.
    dictate_card_spent: bool,
    /// Compare Speech Engines' recording, while it is open.
    speech_clip: Option<speech_compare::Clip>,
    /// Reads of the focused app pane's tree while sneak mode is on.
    sneak_reads: sneak_apps::Reads,
    ax_modes: ax_mode::AxModes,
    /// Scrolls held for an app pane the wheel entered, and counts.
    wheel: app_wheel::Wheel,
    /// Whose key, click or request is being handled now: the person's, unless the control socket
    /// is being served (also a key or click it injects) or the tick is doing its own work.
    input: Origin,
    /// `Model::badges` as of this frame.
    badges: std::cell::RefCell<Vec<(ottospace_core::talk::Subject, String)>>,
    /// `Model::badges_of` when `badges` was worked out.
    badges_of: Option<u64>,
    apps: Vec<capture::App>,
    /// Apps started from the list, and where each one's window goes once it has one.
    launching: Vec<Launch>,
    /// The apps found installed, for the picker.
    installed: apps::Scan,
    /// Icons of apps seen so far, by app name. Kept: an icon is read and encoded once.
    icons: HashMap<String, Arc<gpui::Image>>,
    /// A slot's app icon by bundle id, read once a run (`slot_icon`); none: the generic one.
    slot_icons: std::cell::RefCell<HashMap<String, Option<Arc<gpui::Image>>>>,
    /// A problem found at start (settings, font, tasks folder). It stays: unlike `error`, no
    /// later success makes it untrue.
    notice: Option<String>,
    /// `settings.json` as last looked at, and as last read into the core: a change is read
    /// once it has held for one look, so a file an editor is still writing is not.
    settings_looked: Option<config::Stamp>,
    settings_read: Option<config::Stamp>,
    /// The installed themes being listed (`list_themes`).
    themes_list: Option<gpui::Task<()>>,
    /// False: the tasks folder could not be read, so nothing is written to it.
    keeping: bool,
    /// The last task that could not be written, until a write of it succeeds.
    unsaved: Option<String>,
    /// The tasks' files and the thread that writes them.
    task_store: task_store::TaskStore,
    /// What keeping them costs the main thread.
    task_times: task_times::Times,
    /// The row of the bar the pointer is on, if it has a menu: its … shows.
    /// A key closed a row's menu: held on, it is not for what was under the menu.
    row_menu_spent: bool,
    /// Where the right click that opened a row's menu was: the menu is drawn there.
    row_menu_at: Option<gpui::Point<Pixels>>,
    /// When ‹ was pressed, while held (`go_back`): released before the hold's time, it goes back.
    back_held: Option<std::time::Instant>,
    /// What a tick with no window brought (`tick_now`), carried out at the next dispatch: a
    /// closed workspace's panes, its Undo run out.
    held_effects: Vec<Effect>,
    /// Runs of the tick so far, for a test run's state.
    ticks: u64,
    kept_layout: layout_file::Kept,
    unsaved_texts: unsaved::Unsaved,
    /// `keys.json` as last read and written.
    kept_keys: key_use::Kept,
    /// The modifiers the empty tab's list was last drawn with (`keycaps`): input, not model state.
    caps_drawn: Cell<Modifiers>,
    /// Scroll position of the bar's list, so list mode can bring the selected row into view.
    list_scroll: ScrollHandle,
    /// Where list mode's selected row was drawn, and whether a key asked to bring it into view.
    list_focus: ui::Focused,
    reveal_pending: Rc<Cell<bool>>,
    /// The Calendar section's own: at the top when it opens and when its day changes. The frame
    /// it was last drawn in and the day it showed (`calendar::render_calendar`).
    calendar_scroll: ScrollHandle,
    calendar_shown: std::cell::Cell<(u64, i32)>,
    /// The section opened or its day changed: scrolled to now once its height is known.
    calendar_opening: std::cell::Cell<bool>,
    /// The meeting last brought into view: a new selection is (`calendar::render_calendar`).
    calendar_revealed: std::cell::Cell<Option<u64>>,
    /// The second row's tabs, and the tab last brought into view there.
    tabs_scroll: ScrollHandle,
    tabs_shown: Cell<Option<u32>>,
    /// Every scroll area's bar.
    bars: scrollbar::Bars,
    /// The minute of the last look at the clock: the Tasks section's ages are drawn again when it changes.
    minute: u64,
    /// Reads what tags may name, on a thread of its own.
    tags: Option<tags::Reader>,
    /// The repository the agents and skills were last asked for, while the new-task box is open.
    tags_repo: Option<Option<String>>,
    /// Worktrees asked for (`Effect::AddWorktree`) and made, or not, off the main thread.
    worktrees: (Sender<worktree::Made>, Receiver<worktree::Made>),
    /// The local day's start last told to the core (`LocalDay`).
    told_day: u64,
    /// Done's removals of a task's own worktree, off the main thread.
    removals: (Sender<worktree::Removed>, Receiver<worktree::Removed>),
    /// A repository's branches, read off the main thread for where's list (`Effect::ReadBranches`).
    branches:
        (Sender<(String, Vec<ottospace_core::repos::Branch>)>, Receiver<(String, Vec<ottospace_core::repos::Branch>)>),
    /// The user's locks and unlocks of a worktree, off the main thread: why one failed.
    locks: (Sender<Result<(), String>>, Receiver<Result<(), String>>),
    /// What the user's last step did, said for a few seconds as information (`Effect::Told`).
    told: Option<(String, Instant)>,
    /// Jobs waiting for the summarizer (`task_names`: names, needs lines), and whether a call runs.
    naming: Vec<Effect>,
    naming_busy: bool,
    /// Pull requests read with gh; why none are, when the settings say `"repos_prs": "on"`; how many
    /// the user opened (a test run counts them and opens none).
    prs: prs::Reader,
    pr_threads: pr_threads::Reader,
    /// Reads the notes folder at the start and while its names show.
    projects: projects::Reader,
    /// Reads `<home>/routines` while the Routines section is open.
    routines: routines::Reader,
    /// Reads `<home>/factories` and the repositories' own while the Factories section is open.
    factories: factories::Reader,
    lander: factory_land::Lander,
    /// The factories' cities on show (`factory_floor`).
    floors: factory_floor::Floors,
    /// Reads `<home>/apps` while the Apps section is open, and answers apps' pages.
    applets: applets::Reader,
    /// Remote workers' listener and links (`workers` flag).
    workers: workers::Link,
    /// Lists the listed repositories' sessions while the History section is open.
    history: history::Reader,
    /// Reads the workspace checkout's `git status` for the Changes section.
    changes: changes::Reader,
    pr_note: Option<&'static str>,
    /// Frames a checkout dot's pulse asked for (the state's `counts.repo_pulse_frames`, test runs).
    repo_pulse_frames: Cell<u64>,
    /// A read of the checkouts' `HEAD` logs is running (`read_heads`).
    heads_reading: bool,
    /// Frames a working space's mark on the top row asked for (`counts.space_pulse_frames`, test runs).
    space_pulse_frames: Cell<u64>,
    /// A redraw for the breath is asked for and not yet done.
    breath_due: Cell<bool>,
    /// The status bar: the focused folder's checkout, read off the main thread; how its segments
    /// were last shortened; the meeting it last said (`id`, minutes to go, Join), to draw again on a change.
    status_git: status_bar::Reader,
    /// The Mac's load as last sampled (`system_usage`), and its sampler (none in a test run).
    status_usage: ottospace_core::status_bar::Usage,
    /// The spaces whose processes weigh the most, as last sampled: the Mem hover's.
    status_heavy: Vec<ottospace_core::status_bar::Heavy>,
    /// The spaces using the most CPU: the CPU hover's.
    status_busy: Vec<ottospace_core::status_bar::Heavy>,
    /// And those receiving and sending the most (`network_usage`).
    status_moving: Vec<ottospace_core::status_bar::Heavy>,
    usage_reader: Option<status_bar::UsageReader>,
    /// The code city behind a task's empty tab: its files, read off the main thread, and what
    /// the last frame drew of it.
    city: city::Reader,
    /// Go to's file lists, read off the main thread.
    goto_files: goto::Reader,
    /// Explorer panes' folders, read off the main thread; each one's list scroll and the row it last showed.
    explorer_reader: explorer_pane::Reader,
    explorer_scroll: RefCell<HashMap<PaneId, gpui::UniformListScrollHandle>>,
    explorer_shown: RefCell<HashMap<PaneId, (usize, bool)>>,
    /// Review lists' changes, read off the main thread; each one's list scroll and the row it last showed.
    review_reader: review_pane::Reader,
    stack_fetcher: stack_fetch::Fetcher,
    prs_watcher: prs_watch::Watcher,
    review_scroll: RefCell<HashMap<PaneId, gpui::UniformListScrollHandle>>,
    review_shown: RefCell<HashMap<PaneId, usize>>,
    city_drawn: city::Shared,
    city_painter: city::Painter,
    /// A drag of a city's camera in flight; a reset easing back (the place, from, since); the
    /// frames the easing asked for (a test run's count: none at rest).
    city_drag: Option<city::CityDrag>,
    /// A test's `mouse` request holds the middle button: its moves are the middle button's drag.
    middle_held: bool,
    /// A city's camera easing to the model's.
    city_ease: RefCell<Option<city::Ease>>,
    /// City panes that glide in once their first picture shows (`Effect::CityGlide`), and the glides started.
    city_glide: RefCell<Vec<(PaneId, Option<std::time::Instant>)>>,
    city_glides: Cell<usize>,
    /// Each city's checkout's change as its pictures' key holds it (`city::Changes`): copied once a change.
    city_changes: RefCell<HashMap<String, city::Changes>>,
    /// Each repository's pull requests as its own city draws them (`city::pulls`).
    city_pulls: RefCell<HashMap<String, std::rc::Rc<city::pulls::Pulls>>>,
    /// The layers of `config.ts` on in a city, by its folder.
    city_own: RefCell<HashMap<String, std::rc::Rc<city::pins::Pins>>>,
    /// The code city's last wheel or trackpad step: its place moves until `city::WHEELING` after it.
    city_wheeled: Cell<Option<(ottospace_core::model::city::At, std::time::Instant)>>,
    /// The district view a roof's breadcrumb framed: shortcuts stay off while the camera holds it.
    city_crumb: Cell<Option<(ottospace_core::model::city::At, ottospace_core::space::View)>>,
    city_frames: Cell<usize>,
    /// The developer's timed turn of a city in flight, and the last one's numbers.
    city_spin: Option<city::Spin>,
    city_spun: Option<city::Spun>,
    typing_log: Rc<RefCell<typing_log::Log>>,
    /// The developer's timed typing in flight, the last run's numbers, and the program the
    /// next terminal opened runs instead of a shell (`typing::Program`).
    typing: Option<typing::Typing>,
    typing_timed: Option<typing::Timed>,
    typing_program: Option<typing::Program>,
    /// A test run's city under a terminal pane (`city_under`), and that pane's background opacity.
    city_under: Option<(PaneId, f32)>,
    /// The usage limits as last drawn.
    limits_said: Option<ottospace_core::limits::Shown>,
    status_fit: Cell<ottospace_core::status_bar::Fit>,
    status_said: Option<(u64, Option<u64>, bool)>,
    /// A timed On's time left as last drawn (`3h 12m`), to draw again when it changes.
    awake_said: Option<String>,
    pr_opens: u32,
    /// Terminal links the user's ⌘-click opened (a test run opens none).
    link_opens: u32,
    /// HTML reports the user's ask opened (`Effect::OpenReport`), in a test run, which opens none.
    report_opens: u32,
    /// Pages the user's title menu opened in the browser (`Effect::OpenFileInBrowser`), in a test run, which opens none.
    browser_opens: u32,
    /// Each page's file, checked once: a report is written once.
    page_paths: RefCell<HashMap<ottospace_core::model::web::Page, Option<std::path::PathBuf>>>,
    /// The clones on their way (`clone.rs`), and the pickers Local folder… asked for (a test run shows none).
    cloner: clone::Cloner,
    /// Chrome's cookies read for an import (`cookie_import`), and the import's copy.
    cookie_reader: cookie_import::Reader,
    /// When each local access card was first drawn (`local_access`).
    local_seen: std::cell::RefCell<HashMap<(PaneId, u64), Instant>>,
    folder_picks: u32,
    /// Socket calls that file a task and wait for the reader: (the call's number, what to file, where to reply).
    filing: Vec<(u64, Filing, Sender<String>)>,
    /// Tasks Ask's dispatcher filed, waiting for the reader: each its call's number, its ask's id
    /// (`AskTaskFiled`) and its route (`AskRouted`).
    ask_filing: Vec<(u64, u64, u64)>,
    /// How many such calls there were: each has its own number.
    calls: u64,
    /// Reads agent sessions on a thread of its own. `None`: the settings turn it off.
    sessions: Option<sessions::Poller>,
    /// The core holds sessions that were found: cleared when nothing that reads them is on show.
    sessions_listed: bool,
    /// The agent CLIs our panes run, as last told to the core (`PaneAgents`).
    pane_agents: Vec<ottospace_core::sessions::PaneAgent>,
    /// When the panes' processes were last read for it: at most once a second.
    pane_agents_read: Option<Instant>,
    /// The desktop's windows, read for desktop tools.
    desktop: desktop::Reads,
    /// Agents an earlier ottospace left running, looked for while a watched conversation shows.
    strays: strays::Scan,
    /// The last read was for the Tasks section or a session's space (else for Repos or a city).
    sessions_tasks: bool,
    /// The core was told the `session_quiet_minutes` setting.
    sessions_quiet_told: bool,
    /// The user was told that the sessions reader stopped.
    sessions_stopped: bool,
    /// Window ids seen per hosted pid; anything new that appears later gets its own pane.
    known: Vec<(i32, HashSet<u32>)>,
    /// When the live pane went live.
    live_since: Option<Instant>,
    /// The app of the pane that last left live, and when: its own activation may land after.
    left_live: Option<(i32, Instant)>,
    /// How often a pane went live, for tests.
    went_live: u64,
    /// The pane parked because ottospace became active, until it is no longer active.
    left_on_activation: Option<PaneId>,
    /// The hosted app that was the front app at the last look, and the window it showed, to see
    /// one come forward or change window.
    front_hosted: Option<(i32, Option<u32>)>,
    /// The pane to give the keyboard to because its app brought its window forward, kept until
    /// that can be done.
    wanted: Option<PaneId>,
    error: Option<String>,
    /// The last `Effect::Notice`: while `error` says it, it is a refusal, not a failure.
    refused: Option<String>,
    /// `error` while it is the app's own failure, not an answer (`broke`).
    broke: Option<String>,
    /// What the bar holds of `error` (`swap_origin`): a client's answer is not on it.
    bar_line: notice::Held,
    /// `error` as `bar_line` last saw it, and where its text was: the same words said again
    /// are a new line (a new `String`), e.g. the user's refusal after a client's same one.
    error_seen: (Option<String>, Option<usize>),
    /// While a request is served: the line its own steps left (`swap_origin`), a call's member's reply's alone.
    served: Option<Option<Notice>>,
    /// The toast as it comes and goes.
    toast: notices::Toast,
    /// The toast's floating panels, over a live app's window: one a piece (`toast::PIECES`).
    toast_panels: [float_panel::Panel; toast::PIECES],
    /// Ask's panel: what say anything hears, and the dispatcher's answer.
    ask: ask_panel::AskPanel,
    /// A waiting agent's card in a code city (`chat_page::city_card`).
    city_card: chat_page::city_card::CityPage,
    side_rail: side_rail::SideRail,
    /// False in e2e runs, which must never move the user's real windows.
    hosting: bool,
    /// While the window fills its display.
    filled: Option<Filled>,
    /// A zoom of the window (its green button) fills the display instead (`zoom_asks`).
    zoom_asks: bool,
    /// A test run's `ui_gallery`: the components' gallery over the window, or its dialogs' page.
    gallery: Option<ui::gallery::Page>,
    /// Test runs: the pid of the one app that may be hosted.
    host_only: Option<i32>,
    control: Option<Receiver<Call>>,
    /// Remote devices' listener (`remote` flag).
    remote: remote::Listener,
    /// The accessibility overlay's last read. Drawn while `model.ax_overlay` is on.
    ax_overlay: Option<ax_debug::Overlay>,
    /// The meeting timeline's feed reader and what it draws.
    timeline: calendar::Timeline,
    /// What a transcript's streams hear: in a test run, its fixture being replayed.
    listen_feed: Option<listen::Feed>,
    /// What a dictation's mic hears: in a test run, its fixture being replayed.
    dictate_feed: Option<dictate::Feed>,
    /// The real mic, outside a test run, and what the strip shows of it.
    dictate_sound: Option<dictate::Sound>,
    dictate_ears: Option<dictate::Ears>,
    /// Agent mode's pictures of app panes, by pane: their folders (`agent_mode::Looks`).
    looks: agent_mode::Looks,
    /// Recordings of terminals a task's agent asked for (`pane_record_start`).
    recordings: pane_record::Recordings,
    /// Each web pane's last `web_go`, counted: one waiting on its lookup goes only if still the last.
    web_goes: HashMap<PaneId, u64>,
    /// Panes whose window is gone while their app runs, since when (`drop_closed`).
    gone_since: HashMap<PaneId, u64>,
    /// A test run's fixture windows on offer (`window_fixture`), by id: their titles.
    offer_fixtures: HashMap<u32, String>,
    /// Pictures of offered windows that share a title, by id, while offered (`pop_ups`).
    offer_thumbs: HashMap<u32, Arc<gpui::Image>>,
    /// The apps the core asked to look at (`Effect::WatchSlots`), the looks last sent, and a
    /// test run's fixture looks (`slot_windows`).
    slot_watch: Vec<(Option<String>, String)>,
    slot_seen: Vec<ottospace_core::slot::Look>,
    /// Why each waiting slot was not offered a window, as last logged (`slot_miss`): one line a change.
    slot_missed: HashMap<PaneId, Vec<(ottospace_core::model::slots::Miss, usize)>>,
    slot_fixtures: Vec<ottospace_core::slot::Look>,
    next_fixture_window: u32,
    /// The file of the transcript on, if one is kept.
    listen_file: Option<listen::File>,
    /// Files of transcripts that ended, until their end is written.
    listen_ending: Vec<listen_file::Writer>,
    /// What the transcript on hears now, for the meter and its label alone.
    listen_meter: Option<listen_meter::Meter>,
    /// The transcript whose speech model the system is downloading, for its label.
    listen_downloading: Option<String>,
    /// The transcript starting and the recogniser it chose, for its chip until its streams run.
    listen_starting: Option<(String, ear::Ear)>,
    /// Today's files of `transcripts_dir` as last handed to the core, and the one open read-only.
    listen_past: listen::Past,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

/// App icons: drawn 24 points wide, read at 48 pixels: pixel for pixel on a Retina display,
/// and an even half on others. Scaling 64 pixels down to 36 in the shell made them rough.
const ICON_POINTS: f32 = 24.;
const ICON_PIXELS: u8 = 48;

/// An app started from the list, waiting for its first window.
struct Launch {
    app: Installed,
    axis: Axis,
    new_tab: bool,
    since: Instant,
    /// Who asked: the user's new tab joins the task on show once the window is in.
    origin: Origin,
    /// The window a rebuilt pane asked for; else the app's main window, as a click in the list asks.
    wanted: Option<host_window::Wanted>,
    /// How many windows the started app had at the last look, and since when: a rebuilt pane's window
    /// is picked once they have settled (`records::settled`).
    windows: Option<(usize, Instant)>,
}

/// How long to wait for a started app's window before giving up.
const LAUNCH_WAIT: Duration = Duration::from_secs(30);
/// How long a `mouse` request's button stays down with no further request.
const POINTER_IDLE: Duration = Duration::from_secs(5);
/// Longest a test run's reply waits for the frame that draws its request.
const SETTLE_LIMIT: Duration = Duration::from_secs(5);

/// How much of a test run's window stays on screen, in points, at the corner it sits in.
const E2E_SLIVER: f32 = 12.;

/// A test run's window size, `OTTOSPACE_E2E_WINDOW=1024x674` (CI's screen), read only under
/// `OTTOSPACE_E2E`. macOS keeps it no larger than the screen. 8000 at most: 100000 ended the app at start.
fn e2e_window() -> Option<(f32, f32)> {
    std::env::var_os("OTTOSPACE_E2E")?;
    let value = std::env::var("OTTOSPACE_E2E_WINDOW").ok()?;
    let size = value.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    let size = size.filter(|&(w, h): &(f32, f32)| (100. ..=8_000.).contains(&w) && (100. ..=8_000.).contains(&h));
    if size.is_none() {
        eprintln!("OTTOSPACE_E2E_WINDOW={value:?} is not WIDTHxHEIGHT, 100 to 8000 each: the window is 1400x900");
    }
    size
}

/// How long the `s` key snoozes a task: one hour.
const SNOOZE_MS: u64 = 3_600_000;

/// Longest a `wait` request may run: 10 minutes.
const MAX_WAIT_MS: u64 = 600_000;

/// The active displays for the log: how many, and each one's size in points ("1728x1117"),
/// never its name.
fn displays() -> serde_json::Value {
    let sizes: Vec<String> = display::all().into_iter().map(size_of).collect();
    serde_json::json!({ "count": sizes.len(), "sizes": sizes })
}

fn size_of(rect: CGRect) -> String {
    format!("{}x{}", rect.size.width.round(), rect.size.height.round())
}

/// A test run's window floats on every Space; clicks pass through it unless it is put on show
/// (`OTTOSPACE_E2E_SHOW`): tests use the socket, not the mouse.
fn keep_on_top(window: &Window) {
    let click_through = std::env::var_os("OTTOSPACE_E2E_SHOW").is_none();
    if let Some(view) = ns_view(window) {
        // SAFETY: GPUI's own view, on the main thread.
        unsafe { ottospace_mac::window::keep_on_top(view, click_through) };
    }
}

fn apply_display_sync(window: &Window, enabled: bool) {
    if let Some(view) = ns_view(window) {
        // SAFETY: GPUI's own view, on the main thread.
        if let Some(actual) = unsafe { ottospace_mac::window::set_display_sync(view, enabled) } {
            event_log::event("display_sync", serde_json::json!({ "enabled": actual }));
        }
    }
}

/// The window's `NSView`, for the test requests that hand it an event.
fn ns_view(window: &Window) -> Option<*mut std::ffi::c_void> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::AppKit(appkit) => Some(appkit.ns_view.as_ptr()),
        _ => None,
    }
}

/// The models (read only at start) and the default agent a task starts with, as the settings say.
fn set_agents() -> Action {
    let (named, live) = (config::get().settings.agent_models.clone().unwrap_or_default(), config::live());
    Action::SetAgents {
        claude: named.claude,
        codex: named.codex,
        default: live.default_agent.clone(),
        effort: live.default_effort.clone(),
        shows: live.conversation_view.unwrap_or(ottospace_core::settings::DEFAULT_VIEW),
    }
}

impl Workspace {
    fn new(
        hosting: bool,
        host_only: Option<i32>,
        control: Option<Receiver<Call>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.weak_entity();
        let subscriptions = vec![
            cx.observe_window_bounds(window, Self::fill_holds),
            cx.observe_window_bounds(window, Self::note_resize),
            // Clicking ottospace itself (title bar, empty space) raises it over the live window,
            // so hand that pane back to its stream. Ignore the activation that the swap click
            // itself delivers late (the race that used to bounce windows straight back).
            cx.observe_window_activation(window, |this, window, cx| {
                this.tell_focus(cx);
                if !window.is_window_active() {
                    this.keys_seen(false);
                }
                // A web page's focus follows the window's: drawn again, `Pages::sync` tells it.
                cx.notify();
                if !window.is_window_active() {
                    this.left_on_activation = None;
                    // Another app came forward under the Curtain: brought back at once.
                    this.watch_curtain_front(window, cx);
                    return;
                }
                // What another app, Finder say, did to the files on show.
                this.dispatch(Action::ExplorersLook, Origin::System, window, cx);
                let settled = this.live_since.is_some_and(|at| at.elapsed() > Duration::from_millis(400));
                if settled {
                    // The click that caused this may still be on its way: see `click_pane`.
                    this.left_on_activation = this.model.live;
                    this.dispatch(Action::Leave, this.input, window, cx);
                }
            }),
            // A key's binding ran: counted, if the key was the user's. A menu or the palette runs
            // the same action with no keystroke, so it counts for nothing.
            cx.observe_keystrokes(|this, event, _, _| {
                this.key_taken(event.action.as_deref().map_or("none", |action| action.name()));
                if let Some(binding) = event.action.as_deref().and_then(key_use::binding_of) {
                    this.key_used(binding);
                }
            }),
            // Before the key's binding runs, so every ⌘ shortcut leaves sneak mode and then acts,
            // also one whose handler changes no state (⌘C, ⌘V). The quit question takes the key
            // whole: no binding and no key handler sees it.
            cx.intercept_keystrokes(move |event, window, cx| {
                let taken = this.update(cx, |this, cx| {
                    this.key_arrived(&event.keystroke);
                    // A plain ↵ or Esc may be Ask's card's: `key_down` knows.
                    let plain = event.keystroke.modifiers == Modifiers::default();
                    if !plain || !matches!(event.keystroke.key.as_str(), "enter" | "escape") {
                        this.ask_elsewhere(this.input, window, cx);
                    }
                    // After the whole dispatch: a key no binding logged went to a key handler.
                    let workspace = cx.entity();
                    cx.defer(move |cx| workspace.update(cx, |this, _| this.key_taken("handler")));
                    // The Curtain up takes every key whole.
                    if this.curtain_intercepts(window, cx) {
                        this.key_taken("curtain");
                        return true;
                    }
                    let confirm = this.confirm_intercepts(&event.keystroke, window, cx);
                    if confirm {
                        this.key_taken("confirm");
                    }
                    confirm || this.shortcut_leaves_sneak(&event.keystroke, window, cx)
                });
                if taken.unwrap_or(false) {
                    cx.stop_propagation();
                }
            }),
            cx.on_app_quit(|this, _| {
                this.quit_work();
                async {}
            }),
        ];

        // Whether this Mac has the recogniser, asked once: then an app pane may be transcribed.
        cx.spawn_in(window, async move |this, cx| {
            let on = cx.background_executor().spawn(async { listen_live::available() }).await;
            if let Some(on) = on {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.dispatch(Action::ListenAvailable { on }, Origin::System, window, cx)
                });
            }
        })
        .detach();
        // A city's picture made: taken and drawn on the next frame, not at the tick's next run
        // (up to a frame later, out of step with the display: a turn snagged).
        cx.spawn_in(window, async move |this, cx| {
            let Ok(bell) = this.update(cx, |this, _| this.city_painter.bell.clone()) else { return };
            loop {
                bell.rung().await;
                let took = this.update_in(cx, |this, window, cx| {
                    this.read_city(window, cx);
                    this.take_floors(window, cx);
                });
                if took.is_err() {
                    return;
                }
            }
        })
        .detach();
        // A terminal's output: taken and its frame asked for at once, not at the tick's next run
        // (up to a frame later, out of step with the display: a key's echo waited for it).
        // Only the output: what else follows it (an exit, a copy asked for) is the tick's.
        let output_window = Window::window_handle(window);
        cx.spawn(async move |this, cx| {
            loop {
                ottospace_mac::wake::DRAW.rung().await;
                let Ok(echo) = this.update(cx, |this, cx| this.take_output(cx)) else {
                    return;
                };
                if echo {
                    let _ = output_window.update(cx, |_, window, cx| window.draw_after_input(cx));
                }
                // A flood rings again at once: other work on this thread runs between.
                let mut yielded = false;
                std::future::poll_fn(|cx| {
                    if std::mem::replace(&mut yielded, true) {
                        return std::task::Poll::Ready(());
                    }
                    cx.waker().wake_by_ref();
                    std::task::Poll::Pending
                })
                .await;
            }
        })
        .detach();
        // The tick: answer control calls, redraw on new output, keep windows matched to panes;
        // every ~500ms, also look for new and closed windows of hosted apps. Each frame while
        // something moves or waits, or just happened; else asleep until woken, or the next slow
        // look or thing due (`cadence`).
        cx.spawn_in(window, async move |this, cx| {
            let mut clock = cadence::Clock::default();
            let mut wait = cadence::Wait::For(cadence::FRAME_MS);
            loop {
                match wait {
                    // One frame: a wakeup does not cut it short, so the loop runs at most each frame.
                    cadence::Wait::For(ms) if ms <= cadence::FRAME_MS => {
                        cx.background_executor().timer(Duration::from_millis(ms)).await
                    }
                    cadence::Wait::For(ms) => woken_or(cx.background_executor().timer(Duration::from_millis(ms))).await,
                    cadence::Wait::Woken => ottospace_mac::wake::woken().await,
                }
                // Its quit done, nothing more is read or written while Chromium shuts down.
                if this.read_with(cx, |this, _| this.quit_done).unwrap_or(true) {
                    return;
                }
                let ticks = clock.step(loop_ms(), ottospace_mac::wake::take());
                let load = this.update_in(cx, |this, window, cx| {
                    this.ticks += 1;
                    if give_back::signalled() {
                        cx.quit();
                    }
                    this.serve_control(window, cx);
                    this.serve_remote(window, cx);
                    this.answer_config_ts();
                    this.sync_viewers(window, cx);
                    this.sync_saves(window, cx);
                    this.sync_language(window, cx);
                    this.sync_program_waits(window, cx);
                    this.sync_unsaved(window, cx);
                    this.sync_tasks(cx);
                    // A grammar's query built aside: what was drawn plain or by the lexer, again.
                    if crate::syntax::take_built() {
                        cx.notify();
                    }
                    this.take_tags(window, cx);
                    this.take_files(window, cx);
                    this.take_explorer_reads(window, cx);
                    this.take_review_reads(window, cx);
                    this.take_stacks(window, cx);
                    this.tick_prs_watch(window, cx);
                    this.store_layout(false);
                    this.store_key_use(false);
                    if ticks.every(15, 0) {
                        this.follow_terminal(window, cx);
                        this.poll_sessions(window, cx);
                        this.read_titles(cx);
                        this.read_status_checkout(cx);
                        this.weigh_status_roots();
                    }
                    // Each step: a read or picture made wakes the loop, and shows at once.
                    this.read_city(window, cx);
                    this.take_floors(window, cx);
                    this.end_demos(window, cx);
                    this.city_card_glide(window, cx);
                    this.city_stop_go(window, cx);
                    this.read_status_usage(cx);
                    this.poll_desktop(window, cx);
                    this.listen_menu_bar(window, cx);
                    if ticks.every(60, 0) {
                        this.listen_read_past(window, cx);
                    }
                    // The green button, Window ▸ Zoom or a title bar double-click: only the user's hand.
                    // SAFETY: GPUI's own view, on the main thread.
                    let main = ns_view(window).map(|view| unsafe { ottospace_mac::window::number(view) });
                    // Under the Curtain the user's global keys, pinches and zoom are taken, never acted on.
                    let covered = this.model.curtain.is_some();
                    if ottospace_mac::window::take_zoom().is_some_and(|zoomed| main == Some(zoomed) && !covered) {
                        this.dispatch(Action::FillDisplay, Origin::User, window, cx);
                    }
                    if hotkey::take_press() {
                        this.key_used(Binding::ReturnKey);
                        this.return_to_ottospace(window, cx);
                    }
                    let changes = ottospace_mac::modifiers::take();
                    if !changes.is_empty() {
                        this.modifier_changes(changes, window, cx);
                    }
                    let presses = ottospace_mac::right_option::take();
                    if (window.is_window_active() || this.side_rail.stage_has) && !covered {
                        this.dictate_presses(presses, window, cx);
                    }
                    this.dictate_take(window, cx);
                    // Trackpad pinches over this window (GPUI delivers none): the user's own.
                    // SAFETY: GPUI's own view, on the main thread.
                    let here = ns_view(window).map(|view| unsafe { ottospace_mac::window::number(view) });
                    for pinch in
                        ottospace_mac::magnify::take().into_iter().filter(|p| Some(p.window) == here && !covered)
                    {
                        let at = point(px(pinch.x as f32), px(pinch.y as f32));
                        this.pinch(at, pinch.magnification as f32, Origin::User, window, cx);
                    }
                    this.comment_tick(window, cx);
                    this.ask_tick(window, cx);
                    this.side_rail_tick(window, cx);
                    if hotkey::take_capture() && !covered {
                        this.key_used(Binding::CaptureKey);
                        // From any app: ottospace comes forward with the picture to draw on.
                        this.error = this.capture_pane(None, Origin::User, window, cx).err();
                        cx.activate(true);
                        cx.notify();
                    }
                    this.with_origin(Origin::System, |this| {
                        this.read_power(window, cx);
                        this.read_call(window, cx);
                        // About every 2 s: slots' looks and Away's clock.
                        if ticks.every(120, 0) {
                            this.look_at_slots(window, cx);
                            this.keep_awake();
                        }
                        if ticks.every(30, 0) {
                            this.host_new_window(window, cx);
                            this.adopt_new_windows(window, cx);
                            this.read_edited(window, cx);
                            this.drop_gone_offers(window, cx);
                            this.drop_closed(window, cx);
                            this.follow_front_app(window, cx);
                            this.host_launched(window, cx);
                            this.refresh_inspector(window, cx);
                            // A snoozed task returns when its time comes, and the offer to undo goes.
                            // A dispatch also carries out what a tick with no window held.
                            let now = now_ms();
                            // The box's clock says local times: a zone change (travel, summer time) follows.
                            if let Some(zone) = calendar::zone_changed(now, this.model.zone) {
                                this.dispatch(Action::SetZone { zone }, Origin::System, window, cx);
                            }
                            if this.model.due(now) || !this.held_effects.is_empty() {
                                this.dispatch(Action::Tick { now }, Origin::System, window, cx);
                                cx.notify();
                            }
                            // An age shown ("5m") changes at most once a minute: draw again then,
                            // while the Tasks section or the drawer is open to show one.
                            let minute = now / 60_000;
                            // The Calendar's now line and its time too.
                            let shown = matches!(this.model.sidebar(), Some(Section::Tasks | Section::Calendar))
                                || this.model.talk.is_some();
                            if minute != this.minute && shown {
                                cx.notify();
                            }
                            this.minute = minute;
                            // The meeting's minutes to go, its start and its end: on the status bar.
                            let said = this.status_meeting().map(|m| (m.id, m.in_min, m.join));
                            if said != this.status_said {
                                this.status_said = said;
                                cx.notify();
                            }
                            // The shown conversation's usage limits, while the window is in front (a test
                            // run's never is). Drawn again as their minute, or what they say, changes.
                            let front = window.is_window_active() || std::env::var_os("OTTOSPACE_E2E").is_some();
                            if front && this.model.limits_wanted(now) {
                                this.dispatch(Action::LimitsAsk { now }, Origin::System, window, cx);
                            }
                            let limits = this.model.limits_shown(now / 60_000 * 60_000);
                            if limits != this.limits_said {
                                this.limits_said = limits;
                                cx.notify();
                            }
                            // A timed On's minute gone: the bar, and the open menu's rows, say it.
                            let left = this.awake_left();
                            if left != this.awake_said {
                                this.awake_said = left;
                                this.dispatch(Action::Tick { now }, Origin::System, window, cx);
                                cx.notify();
                            }
                        }
                        // Tell the core which windows kept another size than their pane's. Not
                        // before the panes were drawn again after the last change: until then
                        // the sizes are those of the layout before it.
                        let drawn = this.renders > this.dispatched_at;
                        // A display that changed moves no window: looked at, not told.
                        if ticks.every(30, 15) {
                            this.fill_holds(window, cx);
                        }
                        for (pane, content, outer, kept) in this.sync_layout(window, cx, ticks.every(30, 15)) {
                            if drawn && this.model.wants_changed(pane, content, outer, kept) {
                                let wants = Action::PaneWants { pane, content, outer, window: kept };
                                this.dispatch(wants, Origin::System, window, cx);
                            }
                        }
                        this.sync_terminals(window, cx);
                        if ticks.every(3, 0) {
                            this.drag_scroll(cx);
                        }
                        // A pulse after a copy or paste is drawn frame by frame, and once more as it ends.
                        let pulse = this.model.clip.as_ref().filter(|clip| clip.pane.is_some());
                        if pulse.is_some_and(|clip| now_ms().saturating_sub(clip.at) < clip::PULSE_MS + 100) {
                            this.clip_frames += 1;
                            cx.notify();
                        }
                        this.sync_agents(window, cx);
                        // A card's time, a look each `notice::BAR_MS`, and as one or the pointer comes or goes.
                        if std::mem::take(&mut this.toast.look_now) || ticks.every(15, 0) {
                            this.run_notice_clocks(window, cx);
                        }
                        // A notice that went, or one that came with no frame asked for.
                        if ticks.every(6, 0) && this.notice_changed() {
                            cx.notify();
                        }
                        if ticks.every(3, 0) {
                            this.sync_toast_panel(window, cx);
                        }
                        // The header's time goes on while an agent runs.
                        let runs = this.model.talk.as_ref().is_some_and(|t| t.open && this.model.agent_runs(&t.task));
                        if runs && ticks.every(30, 0) {
                            cx.notify();
                        }
                        // The lights' timer goes on while a station is lit, also in a session only watched.
                        if ticks.every(60, 0) && this.lights_lit() {
                            cx.notify();
                        }
                        if ticks.every(60, 0) {
                            this.seek_sessions(window, cx);
                        }
                        if ticks.every(15, 7) {
                            this.watch_settings(window, cx);
                            this.sync_config_ts(window, cx);
                        }
                        this.sync_sneak(window, cx);
                        this.sync_row_menu(window, cx);
                        this.sync_city_small(window, cx);
                        this.sync_rail_room(window, cx);
                        this.sync_agent_looks();
                        this.read_sneak_app(window, cx);
                        this.take_ax_mode(window, cx);
                        this.tick_timeline(window, cx);
                        this.take_worktrees(window, cx);
                        this.take_clones(window, cx);
                        this.take_curtain_answers(window, cx);
                        this.read_hosted(window, cx);
                        this.sync_curtain_covers(cx);
                        this.sync_curtain_guard(window);
                        this.sync_behind(window);
                        // A minute.
                        if ticks.every(3750, 0) {
                            this.sweep_audits(window, cx);
                        }
                        this.watch_curtain_front(window, cx);
                        this.take_cookie_news(window, cx);
                        this.tell_day(window, cx);
                        this.tell_disk(window, cx);
                        this.tick_prs(window, cx);
                        this.tick_pr_threads(window, cx);
                        this.tick_projects(window, cx);
                        this.tick_routines(window, cx);
                        this.tick_factories(window, cx);
                        this.tick_lands(window, cx);
                        this.tick_applets(window, cx);
                        this.tick_own_section(window, cx);
                        this.tick_status_items(window, cx);
                        this.tick_tags(window, cx);
                        this.tick_live_items(window);
                        this.tick_workers(window, cx);
                        this.tick_history(window, cx);
                        this.tick_changes(window, cx);
                        if ticks.every(60, 30) {
                            this.read_heads(cx);
                        }
                        this.watch_displays(window, cx);
                    });
                    this.take_snapshots(window, cx);
                    if this.hosted.values().any(|h| h.latest.dirty.swap(false, Relaxed)) {
                        this.output = true;
                        cx.notify();
                    }
                    this.watch_frames(window, cx);
                    this.load(cx)
                });
                let Ok(load) = load else { break };
                wait = clock.wait(loop_ms(), load);
            }
        })
        .detach();

        // Native fullscreen would move ottospace to its own Space, where other apps' windows
        // cannot follow. Make the green button zoom instead, and the zoom fill the display.
        let mut zoom_asks = false;
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::AppKit(appkit) = handle.as_raw()
        {
            unsafe { ottospace_mac::window::zoom_instead_of_fullscreen(appkit.ns_view.as_ptr()) };
            // SAFETY: GPUI's own view, on the main thread.
            zoom_asks = unsafe { ottospace_mac::window::zoom_asks(appkit.ns_view.as_ptr()) };
            // A held wheel's drag reaches the view: it pans the code city.
            unsafe { ottospace_mac::window::other_drags(appkit.ns_view.as_ptr()) };
        }
        // A run with hosting off never activates the app, so keep its window visible another
        // way. Not with hosting on: a floating ottospace would cover the live app window.
        if !hosting {
            keep_on_top(window);
        }

        let focus = cx.focus_handle();
        window.focus(&focus);
        cx.observe_window_activation(window, |this, window, cx| {
            // To a moved pane's window: its own to tell (`stage_keys_follow`).
            if !window.is_window_active() && !this.model.stage_keys() {
                this.dictate_focus_lost(window, cx);
            }
        })
        .detach();
        let mut model = Model::default();
        model.update(Action::SetRepoDirs { dirs: config::repo_dirs() }.sent_by(Origin::System));
        // The Tasks section as the user last grouped it.
        let view = config::get().settings.tasks_view.unwrap_or_default();
        model.update(Action::TasksView { view }.sent_by(Origin::System));
        // Stay awake as the user last picked; the power source is read off the main thread.
        let (power, battery) = awake::launch_power();
        model.update(Action::SetPower { power, battery }.sent_by(Origin::System));
        for action in awake::from_settings(&config::get().settings, &model.awake) {
            model.update(action.sent_by(Origin::System));
        }
        if let Some(action) = call_mode::from_settings(&config::get().settings, &model.call_mode) {
            model.update(action.sent_by(Origin::System));
        }
        let limits = config::get().settings.max_running_tasks.unwrap_or_default();
        model.update(Action::MaxRunning { limits }.sent_by(Origin::System));
        let layers = ottospace_core::city_layers::Layers::from_settings(&config::get().settings);
        model.update(Action::CityLayers { layers }.sent_by(Origin::System));
        let range = config::get().settings.sessions_range.unwrap_or_default();
        model.update(Action::SessionsRange { range }.sent_by(Origin::System));
        let settings = &config::get().settings;
        let (on, notify) = (settings.calendar_ics.is_some(), settings.calendar_notify.unwrap_or(true));
        let links_only = settings.calendar_notify_for == Some(ottospace_core::settings::NotifyFor::Links);
        let (hide_free, colors) = (settings.calendar_hide_free.unwrap_or(false), settings.color_rules());
        model.update(Action::SetCalendar { on, notify, links_only, hide_free, colors }.sent_by(Origin::System));
        let projects = Action::SetProjects {
            unread: false,
            on: config::notes_dir().is_some(),
            listed: Vec::new(),
            areas: Vec::new(),
            ideas: None,
        };
        model.update(projects.sent_by(Origin::System));
        let routines = Action::SetRoutines {
            dir: config::routines_dir().map(|dir| dir.to_string_lossy().into_owned()),
            listed: Vec::new(),
            broken: Vec::new(),
        };
        model.update(routines.sent_by(Origin::System));
        let kept = config::read_projects();
        let restore = Action::RestoreProjects { placed: kept.placed, used: kept.used.into_iter().collect() };
        model.update(restore.sent_by(Origin::System));
        // Before what a restore reads: a section behind a flag that is off is not put back.
        model.update(Action::SetFeatures { features: features::startup() }.sent_by(Origin::System));
        // A test run's fixture is a transcript's sound: a terminal pane may be heard.
        if listen::fixture_path().is_some() {
            model.update(Action::ListenFixture.sent_by(Origin::System));
        }
        model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
        let kept = config::load_tasks();
        let unread = kept.unread;
        // A folder that could not be listed is left alone: writing could replace tasks it holds.
        let keeping = kept.error.is_none();
        // A pasted image no kept task names (a draft's, before a quit) goes now.
        conversation::clean_images(&kept.tasks);
        config::tidy_shared();
        model.update(Action::RestoreTasks { tasks: kept.tasks, floor: kept.highest }.sent_by(Origin::System));
        if let Some(arms) = config::read_later_arms() {
            model.update(Action::SetLaterArms { arms }.sent_by(Origin::System));
        }
        if let Some(kept) = config::read_applet_grants() {
            model.update(Action::SetAppletGrants { kept }.sent_by(Origin::System));
        }
        model.update(Action::SetZone { zone: calendar::zone(now_ms()) }.sent_by(Origin::System));
        model.update(Action::RestoreFocus { kept: config::read_focus() }.sent_by(Origin::System));
        model.update(Action::RestoreEvidence { kept: config::load_evidence() }.sent_by(Origin::System));
        // The first problem found at start, for the toast: settings, the font, then tasks.
        let unread = (unread > 0).then(|| format!("tasks: {unread} file(s) in the tasks folder could not be read"));
        let notice = config::get().error.clone().or(terminal::choose_font(window)).or(kept.error).or(unread);
        // An older build's drafts a crash left are deleted, not restored.
        editor::sweep();
        // For the user's own editor (a file no viewer takes): the login shell's environment read ahead, so it
        // opens without the profile's wait.
        terminal::warm_env();
        // The chosen Whisper or Parakeet model loaded ahead, its files in: the first dictation does not wait on it.
        if std::env::var_os("OTTOSPACE_E2E").is_none()
            && let Ok(ear) = ear::Ear::chosen(&model.features)
        {
            std::thread::spawn(move || {
                if ear.files().is_some_and(|files| files.present()) {
                    drop(ear.warm());
                }
            });
        }
        model.update(Action::SystemLook { light: themes::system_light() }.sent_by(Origin::System));
        // What `settings.json` says at start: what is wrong in it stays in the toast until mended.
        let settings_read = config::settings_stamp();
        if let Some(text) = config::get().home.as_ref().map(|_| config::settings_text().unwrap_or_default()) {
            let effects = model.update(Action::SettingsRead { text, written: false }.sent_by(Origin::System));
            // Use the read matching the stamp, falling back to startup's valid keys on a parse error.
            themes::carry_out(&mut model, &effects);
            let settings = effects.iter().find_map(|effect| match effect {
                Effect::ApplySettings { settings } => Some(settings.as_ref()),
                _ => None,
            });
            apply_display_sync(window, settings.unwrap_or(&config::get().settings).developer.display_sync());
        }
        // Before the first tick: a job asked at start must follow `briefer.md`.
        let dir = tags::agents_dir().map(|dir| dir.to_string_lossy().into_owned());
        model.update(Action::SetSavedAgents { saved: tags::saved_agents(), dir }.sent_by(Origin::System));
        // And a task in line is looked at by the first: who starts it is as it was armed.
        model.update(set_agents().sent_by(Origin::System));
        model.update(Action::BugRepo { facts: bug::repo_facts(&config::get().settings) }.sent_by(Origin::System));
        let task_store = task_store::TaskStore::new(model.tasks.all()); // what was read needs no writing back
        let mut this = Self {
            model,
            hosted: HashMap::new(),
            terminals: HashMap::new(),
            viewers: HashMap::new(),
            languages: Default::default(),
            config_ts: Default::default(),
            own_open: None,
            saves: Vec::new(),
            program_waits: Vec::new(),
            program_tickets: 0,
            web: web::Pages::default(),
            quit_done: false,
            relaunch: false,
            reopens: false,
            file_prompts: 0,
            picture_frames: 0,
            editor_frames: Rc::default(),
            retired_pictures: Vec::new(),
            diffs_held: Default::default(),
            strips_wide: Default::default(),
            lines_held: Vec::new(),
            window_picks: 0,
            new_window_asks: [0; 3],
            asked: None,
            titles: HashMap::new(),
            drawer: talk::Drawer::default(),
            cell: terminal::cell_size(window),
            scale: window.scale_factor(),
            dragging: None,
            reporting: None,
            hovered: None,
            link_hover: None,
            focus_told: None,
            drop_at: None,
            divider: None,
            reorder_from: None,
            title_held: Cell::default(),
            bar_held: false,
            bar_zooms: 0,
            reorder_room: 0.,
            held: false,
            abandoned: None,
            injected: false,
            launched_later: false,
            marks: Marks::default(),
            clipboard: clipboard::Clipboard::new(std::env::var_os("OTTOSPACE_E2E").is_some()),
            pasting: None,
            clip_reduced: false,
            clip_frames: 0,
            drag_at: None,
            field: field::Shared::default(),
            pointing: None,
            hover_at: gpui::Point::default(),
            note_field: field::Shared::default(),
            bug_field: field::Shared::default(),
            bug_shot: None,
            bug_pending: false,
            comments: Default::default(),
            picker_field: field::Shared::default(),
            inline_field: field::Shared::default(),
            inspector_field: field::Shared::default(),
            slot_field: field::Shared::default(),
            btw_field: field::Shared::default(),
            shots: HashMap::new(),
            annotate_at: Rc::default(),
            briefs: HashMap::new(),
            no_brief: Default::default(),
            pending: Vec::new(),
            visual_after: Vec::new(),
            key_notice: None,
            recording: None,
            audio_probe: None,
            cells: HashMap::new(),
            frames: HashMap::new(),
            renders: 0,
            dispatched_at: 0,
            seq: 0,
            drawn_seq: 0,
            settles: std::env::var_os("OTTOSPACE_E2E").is_some(),
            settling: Vec::new(),
            sidebar_build: Cell::default(),
            stall: stall::Stall::new(),
            resizes: stall::Resizes::default(),
            rendered_at: None,
            origin: None,
            redraws: 0,
            cmd_taps: Default::default(),
            double_cmds: 0,
            page_reopens: 0,
            awake: Default::default(),
            awake_held: Default::default(),
            awake_holds: 0,
            curtain: Default::default(),
            audits_over: BTreeSet::new(),
            steps: Default::default(),
            stall_log: event_log::Streak::default(),
            key_pending: None,
            echo_draw: None,
            on_display: None,
            window_seen: None,
            hidden_log: event_log::Streak::default(),
            displays_told: None,
            displays_changed: None,
            displays_on: None,
            displays_made_up: false,
            main_window: Window::window_handle(window),
            output: false,
            home: home::Shared::default(),
            controls: sneak::Controls::default(),
            chip_line: Rc::default(),
            rail_cells: Rc::default(),
            sweep: ui::Sweep::default(),
            breath: ui::Sweep::default(),
            seals: seal::Seals::default(),
            ghosts: ghost::Ghosts::default(),
            fly: fly::Fly::default(),
            slides: overlays::Slides::default(),
            all_clear: all_clear::AllClear::default(),
            pane_slide: pane_slide::PaneSlide::default(),
            zooming: zoom::Zooming::default(),
            sneak_spent: false,
            zoom_spent: false,
            dictate_card_spent: false,
            speech_clip: None,
            sneak_reads: sneak_apps::Reads::default(),
            ax_modes: ax_mode::AxModes::default(),
            wheel: app_wheel::Wheel::default(),
            input: Origin::User,
            badges: Default::default(),
            badges_of: None,
            apps: Vec::new(),
            launching: Vec::new(),
            installed: apps::Scan::default(),
            icons: HashMap::new(),
            slot_icons: Default::default(),
            list_scroll: ScrollHandle::new(),
            list_focus: Rc::default(),
            reveal_pending: Rc::default(),
            calendar_scroll: ScrollHandle::new(),
            calendar_shown: std::cell::Cell::new((0, 0)),
            calendar_opening: std::cell::Cell::new(false),
            calendar_revealed: std::cell::Cell::new(None),
            tabs_scroll: ScrollHandle::new(),
            tabs_shown: Cell::new(None),
            bars: scrollbar::Bars::default(),
            minute: 0,
            tags: tags::Reader::start(),
            tags_repo: None,
            worktrees: std::sync::mpsc::channel(),
            removals: std::sync::mpsc::channel(),
            branches: std::sync::mpsc::channel(),
            locks: std::sync::mpsc::channel(),
            told_day: 0,
            told: None,
            naming: Vec::new(),
            naming_busy: false,
            prs: prs::Reader::new(),
            pr_threads: pr_threads::Reader::new(),
            projects: projects::Reader::new(),
            routines: routines::Reader::new(),
            factories: factories::Reader::new(),
            lander: factory_land::Lander::new(),
            applets: applets::Reader::new(),
            workers: workers::Link::default(),
            history: history::Reader::new(),
            changes: changes::Reader::new(),
            pr_note: None,
            repo_pulse_frames: Cell::default(),
            heads_reading: false,
            space_pulse_frames: Cell::default(),
            breath_due: Cell::default(),
            status_git: status_bar::Reader::new(),
            status_usage: Default::default(),
            status_heavy: Vec::new(),
            status_busy: Vec::new(),
            status_moving: Vec::new(),
            usage_reader: None,
            city: city::Reader::new(),
            goto_files: goto::Reader::new(),
            explorer_reader: explorer_pane::Reader::new(),
            explorer_scroll: RefCell::default(),
            explorer_shown: RefCell::default(),
            review_reader: review_pane::Reader::new(),
            stack_fetcher: stack_fetch::Fetcher::new(),
            prs_watcher: prs_watch::Watcher::new(),
            review_scroll: RefCell::default(),
            review_shown: RefCell::default(),
            city_drawn: city::Shared::default(),
            city_painter: city::Painter::new(),
            floors: factory_floor::Floors::default(),
            city_drag: None,
            middle_held: false,
            city_ease: RefCell::new(None),
            city_glide: RefCell::new(Vec::new()),
            city_glides: Cell::new(0),
            city_changes: RefCell::default(),
            city_pulls: RefCell::default(),
            city_own: RefCell::default(),
            city_wheeled: Cell::new(None),
            city_crumb: Cell::new(None),
            city_frames: Cell::new(0),
            city_spin: None,
            city_spun: None,
            typing_log: Rc::default(),
            typing: None,
            typing_timed: None,
            typing_program: None,
            city_under: None,
            limits_said: None,
            status_fit: Cell::default(),
            status_said: None,
            awake_said: None,
            pr_opens: 0,
            link_opens: 0,
            report_opens: 0,
            browser_opens: 0,
            page_paths: RefCell::default(),
            cloner: clone::Cloner::new(),
            cookie_reader: cookie_import::Reader::new(),
            local_seen: Default::default(),
            folder_picks: 0,
            filing: Vec::new(),
            ask_filing: Vec::new(),
            calls: 0,
            sessions: sessions::Poller::start(),
            sessions_listed: false,
            pane_agents: Vec::new(),
            pane_agents_read: None,
            desktop: desktop::Reads::default(),
            strays: Default::default(),
            sessions_tasks: false,
            sessions_stopped: false,
            sessions_quiet_told: false,
            known: Vec::new(),
            live_since: None,
            left_live: None,
            went_live: 0,
            left_on_activation: None,
            front_hosted: None,
            wanted: None,
            error: None,
            refused: None,
            broke: None,
            bar_line: notice::Held::default(),
            error_seen: (None, None),
            served: None,
            toast: notices::Toast::default(),
            toast_panels: Default::default(),
            ask: Default::default(),
            city_card: Default::default(),
            side_rail: Default::default(),
            notice,
            settings_looked: settings_read,
            settings_read,
            themes_list: None,
            keeping,
            unsaved: None,
            task_store,
            task_times: Default::default(),
            row_menu_spent: false,
            row_menu_at: None,
            back_held: None,
            held_effects: Vec::new(),
            ticks: 0,
            kept_layout: layout_file::Kept::default(),
            unsaved_texts: unsaved::Unsaved::new(),
            kept_keys: key_use::Kept::default(),
            caps_drawn: Cell::default(),
            hosting,
            filled: None,
            zoom_asks,
            gallery: None,
            host_only,
            control,
            remote: remote::Listener::default(),
            ax_overlay: None,
            timeline: calendar::Timeline::start(),
            listen_feed: None,
            dictate_feed: None,
            dictate_sound: None,
            dictate_ears: None,
            looks: agent_mode::Looks::default(),
            recordings: pane_record::Recordings::default(),
            web_goes: HashMap::new(),
            offer_fixtures: HashMap::new(),
            offer_thumbs: HashMap::new(),
            gone_since: HashMap::new(),
            slot_watch: Vec::new(),
            slot_seen: Vec::new(),
            slot_missed: HashMap::new(),
            slot_fixtures: Vec::new(),
            next_fixture_window: 0,
            listen_file: None,
            listen_ending: Vec::new(),
            listen_meter: None,
            listen_downloading: None,
            listen_starting: None,
            listen_past: listen::Past::default(),
            focus,
            _subscriptions: subscriptions,
        };
        // Chromium for web panes starts with the app (`web::Pages::start`); a page's paint draws
        // the workspace again.
        // With `web_session_cookies`, session cookies outlive a quit (an imported sign-in's often are).
        this.web.start(config::get().settings.web_session_cookies.unwrap_or(false));
        if this.web.running() {
            let (this, mut app) = (cx.weak_entity(), cx.to_async());
            web::before_shutdown(move || {
                let _ = this.update(&mut app, |this, _| this.quit_work());
            });
            cx.spawn_in(window, async move |this, cx| {
                let mut chat_seen = 0;
                loop {
                    web::PAINTED.rung().await;
                    // Where a page went is the core's (`Action::WebAt`); a paint is drawn.
                    let told = this.update_in(cx, |this, window, cx| {
                        this.web.looked();
                        for (pane, url) in this.web.take_went() {
                            this.dispatch(Action::WebAt { pane, url }, Origin::System, window, cx);
                        }
                        this.local_heard(window, cx);
                        this.applets_heard(window, cx);
                        this.steps_heard(window, cx);
                        this.chat_page_heard(window, cx);
                        this.box_page_heard(window, cx);
                        this.ask_page_heard(window, cx);
                        this.city_card_heard(window, cx);
                        this.pages_lost();
                        cx.notify();
                        // Let the display link coalesce background chat paints while typing elsewhere.
                        let draw = this.chat_page_shown()
                            && this.model.compose.is_none()
                            && this.model.keyboard_terminal().is_none();
                        (this.web.chat_seq(web::ChatHost::Talk), draw)
                    });
                    let Ok((seq, draw)) = told else { return };
                    // The drawer page's new frame drawn now, presented at the display-link tick: one
                    // path to Metal. Presented at the commit too (`displayLayer:`, #853), the two
                    // mixed froze the window until a resize.
                    if draw && seq != chat_seen {
                        let t = Instant::now();
                        if cx.update(|window, cx| window.draw(cx).clear()).is_err() {
                            return;
                        }
                        let ms = t.elapsed().as_secs_f64() * 1e3;
                        chat_trace::mark("forced_draw", || serde_json::json!({ "ms": ms }));
                    }
                    chat_seen = seq;
                }
            })
            .detach();
        }
        config::remove_stale_drafts();
        this.refresh_apps();
        this.offer_installed(cx);
        this.restore_key_use();
        // The user's folder, for a `~/path` typed in a web address.
        this.tell_terminals();
        // After the tasks it names; the windows a run left were given back already.
        if !this.restore_layout(window, cx) && hosting {
            // Repos is the way in while there are no panes: most work starts in a repository.
            this.model.update(Action::ToggleSection { section: Section::Repos }.sent_by(Origin::System));
            // Nothing open yet: the keyboard is in the drawer's new task. Not in a test run, the
            // app-window loop's too: its tests start from normal mode.
            if this.model.welcome() && std::env::var_os("OTTOSPACE_E2E").is_none() {
                this.model.update(Action::OpenCompose { text: String::new() }.sent_by(Origin::System));
            }
        }
        this
    }

    /// Makes `origin` the sender of what is handled from now on. Returns the one before, to put
    /// back. For where the handlers run outside any one call (an injected key or pointer event);
    /// everywhere else `with_origin`.
    fn swap_origin(&mut self, origin: Origin) -> Origin {
        // What was said since the last swap was the step of the sender now left.
        self.bar_line = self.held_now();
        // Not what the system said meanwhile (a tick's, a thread's).
        let own = self.input != Origin::System && self.error_said();
        if self.served.is_some() && own {
            self.served = Some(self.error_line());
        }
        self.error_seen = (self.error.clone(), self.error_at());
        std::mem::replace(&mut self.input, origin)
    }

    /// What the bar holds of `error`, with what the sender's step has said since the last swap:
    /// a client's answer is its reply's alone, and its failure never over the user's (`Held::after`).
    pub(crate) fn held_now(&self) -> notice::Held {
        if !self.error_said() {
            return self.bar_line.clone();
        }
        let is = |mark: &Option<String>| self.error.is_some() && self.error == *mark;
        let kind = notice::said(is(&self.refused), is(&self.broke), self.input);
        self.bar_line.after(self.error.clone().map(|text| Notice { kind, text }), self.input)
    }

    /// `error` was set since the last swap, the same words too.
    fn error_said(&self) -> bool {
        (&self.error, self.error_at()) != (&self.error_seen.0, self.error_seen.1)
    }

    /// Where `error`'s text is kept.
    fn error_at(&self) -> Option<usize> {
        self.error.as_ref().map(|error| error.as_ptr() as usize)
    }

    /// The app's own failure (a shell or agent not started, a file not written, a window of
    /// the user's moved): on the bar whoever's step found it.
    pub(crate) fn broke(&mut self, why: String) {
        (self.error, self.broke) = (Some(why.clone()), Some(why));
    }

    /// Who sends a focus that follows a launch: the system's once it comes later than the click,
    /// so it takes no keyboard from what the user types in by then.
    pub(crate) fn follow_up(&self) -> Origin {
        if self.launched_later { Origin::System } else { self.input }
    }

    /// Runs `f` with `origin` as the sender, then puts the previous sender back.
    fn with_origin<R>(&mut self, origin: Origin, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = self.swap_origin(origin);
        let result = f(self);
        self.swap_origin(before);
        result
    }

    /// The one path that changes state: updates the model, then carries out its effects.
    /// `origin`: who sent the action. The person's own keys and clicks pass `self.input`.
    /// ⌃- / ⌃=: back or forward a space. With nowhere to go the key goes on: a terminal's ⌃- is undo.
    fn go_history(&mut self, steps: i32, window: &Window, cx: &mut Context<Self>) {
        // From a definition gone to: back to where it was asked first.
        if steps == -1 && self.model.language_back() {
            let back = ottospace_core::model::language::Step::Back;
            self.dispatch(Action::Language(back), self.input, window, cx);
            return;
        }
        if self.model.history_target(steps).is_none() {
            return cx.propagate();
        }
        self.dispatch(Action::SpaceHistory { steps }, self.input, window, cx);
    }

    /// What a quit does for ottospace itself, once: before Chromium's shutdown, which may end the app
    /// (`web::before_shutdown`), else as GPUI quits.
    fn quit_work(&mut self) {
        if std::mem::replace(&mut self.quit_done, true) {
            return;
        }
        // A draft does not outlive the run: what was kept of it goes.
        if let Some(draft) = self.model.capture.as_ref().map(|bar| bar.draft.clone()) {
            self.drop_capture(&draft, None);
        }
        // Every quit ends here: ⌘Q, the menu, the close button, `ctl quit`, a signal.
        self.typing_log.borrow_mut().tick(Instant::now(), None, true);
        self.applets_logged(true);
        event_log::event("quit", serde_json::json!({ "hosted": self.hosted.len(), "relaunch": self.reopens }));
        // Ideas typed since the last save: only their saves are carried out, no window being there.
        self.save_ideas(|this, action| {
            for effect in this.model.update(action.sent_by(Origin::System)) {
                match effect {
                    Effect::SaveFile { file, text, save, expect, in_place, renames } => {
                        this.save_file(&file, text, save, expect, [in_place, renames])
                    }
                    Effect::IdeaDrop { file } => projects::drop_empty(Path::new(&file)),
                    _ => {}
                }
            }
        });
        // The layout first, while its panes and terminals are all there.
        self.store_layout(true);
        self.unsaved_quit();
        self.design_quit();
        self.tasks_quit();
        self.store_key_use(true);
        // A transcript's file gets its end now: lines were written as they came.
        self.listen_quit();
        self.curtain_quit();
        remote::quit();
        self.config_ts_pressed();
        self.config_ts.quit();
        // Its agents end with it: none is left on a session, to hold it from the next run.
        self.drawer.agents.values().for_each(|agent| agent.terminal.signal(libc::SIGHUP));
        self.drawer.native.clear();
        self.drawer.stopping.clear();
        // After them: none can write the armed routines after this.
        self.routines.quit(&self.model.routines.kept());
        // Accessibility modes off before the windows move back: Chrome's animate with it on.
        self.ax_mode_quit();
        self.hosted.drain().for_each(|(_, hosted)| {
            hosted.give_back();
        });
        if self.control.is_some() {
            // The socket and the lock file `control::serve` made beside it.
            let _ = std::fs::remove_file(control::path());
            let _ = std::fs::remove_file(control::path().with_extension("lock"));
            // Its agents' pass files: they end with it.
            pass::sweep(&pass::folder());
        }
        running::remove();
        caps_return::quit();
        dock::quit();
        whisper::quit();
        if !chat_trace::drain(Duration::from_millis(100)) {
            eprintln!("chat trace did not drain on quit");
        }
        if !event_log::drain() {
            eprintln!("event log did not drain on quit");
        }
        self.opens_again();
    }

    fn dispatch(&mut self, action: Action, origin: Origin, window: &Window, cx: &mut Context<Self>) -> Vec<Effect> {
        if self.side_rail_box_window(window) {
            return self.dispatch_in_main(action, origin, cx);
        }
        if self.side_rail_opens(&action, window) {
            let sent = self.dispatch_in_main(action, origin, cx);
            self.side_rail_main_forward(cx);
            return sent;
        }
        self.side_rail.stage_user |= origin == Origin::User;
        // A task GPUI still runs while Chromium shuts down changes nothing kept: an agent ended by the quit
        // is not one that stopped.
        if self.quit_done {
            return Vec::new();
        }
        // Nothing writes or sends a draft the user cannot see.
        let action = if origin == Origin::User { self.box_unseen_as(action) } else { action };
        if origin == Origin::User && self.draft_unseen(&action) {
            return Vec::new();
        }
        self.chat_page_soon(cx);
        self.box_page_soon(cx);
        // Pasted or dictated into the composer: ⌘A is its.
        if origin == Origin::User && matches!(action, Action::FieldEdit { .. }) {
            self.chat_page_unpress();
        }
        // What follows an action is the tick's: it runs each frame for a while. Not the system's:
        // the tick's own, or a thread's that woke it (a redraw it asks for wakes it as a frame).
        if origin != Origin::System {
            ottospace_mac::wake::post();
        }
        // The time it happens at: a task done now is done now, not at the last read.
        let now = now_ms();
        // "New window" waits from the moment it is picked, not from the last read.
        let picks_new = matches!(action, Action::PickerChoose { index } if self.model.chooses_new_window(index))
            // A recording's cap counts from now, not the last read.
            || matches!(action, Action::PaneRecordStart { .. });
        let stale = now.saturating_sub(self.model.now()) >= 1_000 || picks_new;
        if stale && !matches!(action, Action::Tick { .. }) {
            self.dispatch(Action::Tick { now }, Origin::System, window, cx);
        }
        // The user's close of an owned window: whether it has unsaved changes, read now.
        if let (Origin::User, Action::Close { pane }) = (origin, &action) {
            self.edited_now(pane.or(self.model.focused), window, cx);
        }
        // Opening the Repos section reads the list again: repositories come and go on disk.
        let opens_repos = self.model.sidebar() != Some(Section::Repos);
        if opens_repos && matches!(action, Action::ToggleSection { section: Section::Repos }) {
            self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
        }
        // A checkout's menu, and its Delete worktree…: read again, a lock taken or let go since counts.
        let checkout =
            matches!(&action, Action::RowMenu { row: MenuOf::Row(ottospace_core::list::ListRow::Repo(_)), .. });
        // A Resume too: a worktree removed since is added back (`regain_worktree`).
        let resume = matches!(action, Action::TalkStart);
        if checkout || resume || matches!(action, Action::WorktreeDelete { .. } | Action::WorktreesDelete) {
            self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
        }
        // A client's key, click or label at the user's draft, the drawer's ⌘⇧R or →, Done and Later, or a
        // done task's Clear: its reply's `notice` says why it did nothing.
        let said = [
            ottospace_core::capture::DRAFT_USERS,
            ottospace_core::model::rail::DRAWER_USERS,
            ottospace_core::model::finish::USERS_ALONE,
            ottospace_core::model::finish::NEW_TASK_USERS,
            ottospace_core::model::worktrees::NEW_TASK_USERS,
            ottospace_core::model::worktrees::GROUP_USERS,
            ottospace_core::tasks::CLEAR_USERS,
        ];
        if let Some(why) =
            self.model.refusal(&action, origin).filter(|why| origin == Origin::Socket && said.contains(why))
        {
            self.error = Some(why.into());
        }
        let line = self.model.compose_line().cloned().map(|line| (line, self.model.compose_typing()));
        let field = self.model.field().map(|(of, _)| of);
        // The core has no clock: a task filed now is stamped with the time told here.
        // So is the notice that offers a mouse move back: it counts its seconds from here.
        let files = matches!(
            action,
            Action::TaskAdd { .. }
                | Action::TaskFromLine { .. }
                | Action::ComposeSubmit { .. }
                | Action::ComposeEnter
                | Action::ComposeThere
                | Action::SessionAdopt { .. }
        );
        // So is a capture. And what is open is read again just before a draft is added.
        let captures = matches!(action, Action::CaptureStart { .. });
        if matches!(action, Action::ComposeSubmit { .. } | Action::ComposeEnter | Action::ComposeThere)
            && self.model.capture.is_some()
        {
            self.model.update(Action::CaptureFacts { facts: self.pane_facts() }.sent_by(Origin::System));
        }
        let row = matches!(
            action,
            Action::RowSnooze { .. } | Action::RowHold { .. } | Action::RowDismiss { .. } | Action::ListDismiss
        );
        // And a paste: its pane pulses from now.
        let pastes = matches!(action, Action::Paste { .. });
        if files || row || captures || pastes {
            self.tick_now();
        }
        let name = trace::name(&action);
        // The centred box: where it was, for its ghost once it leaves.
        let (boxed, entered) = (self.fly_before(), matches!(action, Action::ComposeEnter | Action::ComposeThere));
        let shut = (self.model.sidebar().is_none(), self.model.drawer_collapsed());
        let closed = self.model.compose.is_none();
        let loses = if origin == Origin::User { self.model.quit_loses() } else { Vec::new() };
        let agrees = origin == Origin::User && matches!(action, Action::QuitConfirm);
        let rewrapped = matches!(action, Action::ViewerWraps { .. });
        if matches!(action, Action::ViewerText { .. }) {
            self.reread();
        }
        if let Action::ViewerRead { pane, .. } = action {
            self.diff_reread(pane);
        }
        let mut effects = self.model.update(action.sent_by(origin));
        self.sync_draft();
        // Long lines broken again as they are typed, before they are drawn.
        let again = self.wraps_due(window, cx);
        if !again.is_empty() || rewrapped {
            effects.extend(again.into_iter().flat_map(|wraps| self.model.update(wraps.sent_by(Origin::System))));
            self.wrapped(&effects);
        }
        // A yes to the quit question lets go of the unsaved text it named, no other.
        if effects.contains(&Effect::Quit) {
            self.unsaved_texts.agreed = loses;
            self.reopens = self.relaunch && agrees;
        }
        // The question gone, however it went: a later quit is no Relaunch.
        self.relaunch &= self.model.confirm.as_ref().is_some_and(|confirm| confirm.quits());
        self.gate_app_acts();
        // The box the core opened at an empty place's foot: what ⌘N's would know (`new_task`).
        if closed && self.model.compose_placed() {
            self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
            self.tell_compose_context(cx);
        }
        // A client's or the system's step that opened an overlay over the user's panes: logged, not refused.
        let opened = [
            ("sidebar", shut.0 && self.model.sidebar().is_some()),
            ("drawer", shut.1 && !self.model.drawer_collapsed()),
        ];
        for (side, _) in opened.into_iter().filter(|(_, opened)| *opened && origin != Origin::User) {
            event_log::event("overlay_opened", serde_json::json!({ "side": side, "by": format!("{origin:?}") }));
        }
        let into = effects.iter().find_map(|effect| match effect {
            Effect::TaskFill(pane) => Some(*pane),
            _ => None,
        });
        self.fly_after(boxed, entered, into);
        self.seq += 1;
        let made: Vec<String> = effects.iter().map(|effect| trace::name(effect)).collect();
        let fields =
            serde_json::json!({ "seq": self.seq, "name": name, "origin": trace::name(&origin), "effects": made });
        trace::record("action", fields);
        if self.model.field().map(|(of, _)| of) != field {
            self.field_changed_hands();
        }
        // The line in the new-task box changed: ask what its tags may name. The answer comes
        // later (`take_tags`): reading it is disk I/O, never done here.
        // Also when the cursor moved into another path: what finishes it is listed for it.
        // And when its repository picker chose another: its skills are read from there.
        match self.model.compose_line().cloned().map(|line| (line, self.model.compose_typing())) {
            Some(now) if line.as_ref() != Some(&now) || self.tags_repo != Some(self.model.compose_repo()) => {
                self.ask_tags(now.0, now.1)
            }
            Some(_) => {}
            None => self.tags_repo = None,
        }
        self.dispatched_at = self.renders;
        self.store_tasks();
        self.layout_changed();
        let held = std::mem::take(&mut self.held_effects);
        if !held.is_empty() {
            self.with_origin(Origin::System, |this| this.carry_out(&held, window, cx));
        }
        // What an effect dispatches in turn (a picked app's pane, a label's control) has the same sender.
        self.with_origin(origin, |this| this.carry_out(&effects, window, cx));
        self.log_notices();
        // Before the next request: a key it types goes to a program already told it has the focus.
        self.tell_focus(cx);
        cx.notify();
        effects
    }

    /// Drafts `given` for task `from`'s agent (`session_send`): the reply.
    fn session_send(
        &mut self,
        from: TaskId,
        given: ottospace_core::drafts::Given,
        title: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> String {
        if let Some(why) = self.model.draft_refusal(from, &given) {
            return control::error(&why);
        }
        let draft = Action::SessionSendDraft { from, given: Box::new(given), title, at: now_ms() };
        self.dispatch(draft, Origin::Socket, window, cx);
        let id = self.model.tasks.get(from).and_then(|t| t.drafts.iter().map(|d| d.id).max());
        serde_json::json!({ "ok": true, "status": "pending", "draft": id }).to_string()
    }

    fn carry_out(&mut self, effects: &[Effect], window: &Window, cx: &mut Context<Self>) {
        let another_goes_live = effects.iter().any(|effect| matches!(effect, Effect::Live(_)));
        // Every window of this pass that could not be hosted, not only the last.
        let asked = effects.iter().any(|effect| matches!(effect, Effect::HostWindow { .. }));
        let mut unhosted: Vec<String> = Vec::new();
        // What became of the agents asked for, told once the effects are carried out.
        let mut agents: Vec<Action> = Vec::new();
        // What the user's ask leads to, theirs too (a report opened in a viewer).
        let mut users: Vec<Action> = Vec::new();
        for effect in effects {
            match effect {
                Effect::StartAgent { task, start, cwd, brief, command } => {
                    // Before the program starts: a session it writes cannot say it began earlier.
                    let at = now_ms();
                    match self.start_agent(task, start, cwd.as_deref(), brief.as_deref(), command.as_deref()) {
                        Ok(session) => {
                            self.drawer.failed.remove(task);
                            agents.push(Action::AgentStarted { task: task.clone(), session, at })
                        }
                        Err(why) => {
                            self.drawer.failed.insert(task.clone());
                            self.broke(format!("agent: {why}"));
                            agents.push(Action::AgentExited { task: task.clone() });
                        }
                    }
                }
                Effect::StopAgent { task } => agents.extend(self.stop_agent(task)),
                // Not written (its agent had ended): the core puts it back first in the queue.
                Effect::AgentSend { task, text } => {
                    if !self.native_input(task, NativeInput::Send(text.clone(), Vec::new())) {
                        let failed =
                            Action::AgentSendFailed { task: task.clone(), text: text.clone(), images: Vec::new() };
                        drop(self.dispatch(failed, Origin::System, window, cx));
                    }
                }
                // Its images read from their files now: the drop after it in this step removes them.
                Effect::AgentSendWith { task, text, images } => {
                    let (noted, read) = self.message_of(text, images);
                    if !self.native_input(task, NativeInput::Send(noted, read)) {
                        let failed =
                            Action::AgentSendFailed { task: task.clone(), text: text.clone(), images: images.clone() };
                        drop(self.dispatch(failed, Origin::System, window, cx));
                    }
                }
                Effect::ImagesDrop { images } => self.drop_images(images, cx),
                Effect::AgentAnswer { task, ticket, allow, message } => {
                    let answer = NativeInput::Answer { ticket: *ticket, allow: *allow, message: message.clone() };
                    drop(self.native_input(task, answer));
                }
                Effect::AgentAnswers { task, ticket, answers } => {
                    let answers = NativeInput::Answers { ticket: *ticket, answers: answers.clone() };
                    drop(self.native_input(task, answers));
                }
                Effect::AgentInterrupt { task } => drop(self.native_input(task, NativeInput::Interrupt)),
                Effect::RemoteInput { pane, text } => {
                    if let Some(terminal) = self.terminals.get(pane) {
                        terminal.write_remote(text.clone().into_bytes());
                    }
                }
                Effect::AgentReadLimits { task } => drop(self.native_input(task, NativeInput::ReadLimits)),
                Effect::AgentSetModel { task, model } => {
                    drop(self.native_input(task, NativeInput::SetModel(model.clone())))
                }
                Effect::AgentSetPermission { task, mode } => {
                    drop(self.native_input(task, NativeInput::SetPermission(*mode)))
                }
                Effect::AgentSideQuestion { task, id, question, history } => {
                    agents.extend(self.side_question(task, *id, question, history))
                }
                Effect::AgentMoved { from, to } => self.move_agent(from, to),
                Effect::MeetingAlert { .. } | Effect::OpenLink { .. } | Effect::CalendarRetry => {
                    self.meeting_effect(effect)
                }
                Effect::ReadSession { runner, id, past } => agents.extend(self.read_session(runner, id, *past)),
                Effect::ReadModels { asked, runners } => self.read_models(*asked, runners, window, cx),
                Effect::ReadUsage { asked, runners } => self.read_usage(*asked, runners, window, cx),
                Effect::HostSlot { pane, pid, window: id } => self.host_slot(*pane, *pid, *id, window, cx),
                Effect::WatchSlots { apps } => {
                    self.slot_watch = apps.clone();
                    self.slot_seen.retain(|look| {
                        apps.iter().any(|(b, n)| {
                            ottospace_core::records::same_app((b.as_deref(), n), (look.bundle.as_deref(), &look.name))
                        })
                    });
                }
                Effect::GiveBack { pane } => self.give_back_slot(*pane),
                Effect::SlotSwapped { a, b } => self.swap_hosted(*a, *b),
                // The log's line is written where the offer was sent (`offer_window`).
                Effect::Placed { .. } => {}
                // Played where the step was sent (`fly_after`).
                Effect::TaskFill(_) => {}
                // Starts at its first picture (`render_city`); under Reduce Motion it is in place at once.
                Effect::CityGlide(pane) => {
                    if !dial::calm() {
                        self.city_glide.borrow_mut().push((*pane, None));
                    }
                }
                Effect::CityBack { at, from } => self.city_back(*at, *from),
                Effect::CityGlow { at, task } => self.city_card_glow(*at, *task),
                Effect::HostOffer { pane, pid, window: id } => self.host_offer(*pane, *pid, *id, window, cx),
                Effect::Opened(id) => {
                    if self.model.pane(*id).is_some_and(|p| p.kind == Kind::Terminal) {
                        // The shell learns where it runs, so a program in it can name its own pane.
                        let tab = self.model.tab_of(*id);
                        let mut vars = vec![("OTTOSPACE_PANE", id.to_string())];
                        vars.extend(tab.map(|tab| ("OTTOSPACE_TAB", tab.to_string())));
                        // A terminal opened for a task names it: an agent there can ask for its brief.
                        let task = self.model.tabs.iter().find(|t| Some(t.id) == tab).and_then(|t| t.space.task());
                        vars.extend(task.map(|task| ("OTTOSPACE_TASK", task.to_string())));
                        let cwd = self.model.pane(*id).and_then(|pane| pane.cwd.as_deref());
                        // A workbook's terminal shows what it showed when saved: the core says so next.
                        let history = effects.iter().find_map(|effect| match effect {
                            Effect::History { pane, history } if pane == id => Some(history),
                            _ => None,
                        });
                        let spawned = Instant::now();
                        // ⌃G on a file no viewer takes: the user's editor on it, not a shell.
                        let edits = effects.iter().find_map(|effect| match effect {
                            Effect::EditFile { pane, path } if pane == id => Some(path),
                            _ => None,
                        });
                        let started = if let Some((host, login)) = effects.iter().find_map(|effect| match effect {
                            Effect::HostSignIn { pane, host, login } if pane == id => Some((host, *login)),
                            _ => None,
                        }) {
                            self.sign_in_terminal(host, login, &vars)
                        } else if let Some(host) = effects.iter().find_map(|effect| match effect {
                            Effect::HostShell { pane, host } if pane == id => Some(host),
                            _ => None,
                        }) {
                            self.shell_terminal(host, &vars)
                        } else if let Some(path) = edits {
                            Terminal::edit(path, &vars)
                        } else if let Some(program) = self.typing_program.take() {
                            program.start()
                        } else {
                            if self.model.features.on(Feature::TerminalEditor) {
                                vars.extend(shell_setup::vars());
                            }
                            Terminal::spawn(&vars, cwd, history)
                        };
                        match started {
                            Ok(terminal) => drop(self.terminals.insert(*id, terminal)),
                            Err(err) => self.broke(format!("terminal: {err}")),
                        }
                        let (took, ok) = (spawned.elapsed().as_millis() as u64, self.terminals.contains_key(id));
                        trace::record("terminal_spawn", serde_json::json!({ "pane": id, "took_ms": took, "ok": ok }));
                    }
                }
                Effect::Closed(pane) => {
                    web::unused(pane.id);
                    self.cells.remove(&pane.id);
                    self.frames.remove(&pane.id);
                    self.marks.borrow_mut().retain(|mark, _| {
                        ![
                            Mark::Header(pane.id),
                            Mark::Close(pane.id),
                            Mark::ViewerMarked(pane.id),
                            Mark::ViewerCaret(pane.id),
                            Mark::ViewerDrawn(pane.id),
                            Mark::ViewerTrail(pane.id),
                            Mark::ViewerGlow(pane.id),
                            Mark::ViewerPlus(pane.id),
                        ]
                        .contains(mark)
                    });
                    self.terminals.remove(&pane.id); // drop ends its shell
                    self.forget_viewer(pane.id);
                    self.diffs_held.remove(&pane.id);
                    if let Some(hosted) = self.hosted.remove(&pane.id) {
                        hosted.release();
                    }
                }
                Effect::Parked(id) => {
                    let live_since = self.live_since.take();
                    let (geo, keep) = self.pane_geo(window, cx);
                    if let Some(hosted) = self.hosted.get_mut(id) {
                        trace::record("park", serde_json::json!({ "pane": id, "window": hosted.window_id }));
                        let rect = geo.on_screen(hosted.bounds.get());
                        let crop = hosted.crop_at(rect, geo.top_limit());
                        let scale = geo.scale;
                        hosted.park(pane_rect(rect, keep, false, crop).size, scale, crop);
                        hosted.resume(scale);
                        // Live under a second: `follow_front_app` may not have seen the app's own
                        // activation from going live yet, and must not take it for the user's.
                        if live_since.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
                            self.left_live = Some((hosted.pid, Instant::now()));
                        }
                        // Going live activated the app. If it still has the keyboard, take it
                        // back, or keys keep going to its off-screen window while the status
                        // bar shows no mode. If the user moved to a third app, leave them there.
                        // Not when another pane goes live in this same step: that pane's app is
                        // taking the keyboard, and ottospace must not race it.
                        if !another_goes_live && ax::is_frontmost(hosted.pid) {
                            cx.activate(true);
                        }
                    }
                }
                Effect::PickWindows { app } => self.pick_windows(app, window, cx),
                Effect::NewWindow { app, bundle, recipe } => {
                    self.new_window(app, bundle.as_deref(), *recipe, window, cx)
                }
                Effect::CloseWindow { pane, window: id } => self.close_window(*pane, *id),
                Effect::Failed { text } => self.broke(text.clone()),
                Effect::HostPicked { app, window: id, axis, new_tab } => {
                    self.host_picked(app, *id, *axis, *new_tab, window, cx)
                }
                Effect::LaunchApp { name, path, axis, new_tab } => self.launch_picked(name, path, *axis, *new_tab),
                Effect::MoveMain { to } => self.move_main(*to, window, cx),
                Effect::MoveWindows { moves, by_user } => self.move_windows(moves.clone(), *by_user, cx),
                Effect::OpenApp { app, front } => self.open_desktop_app(app.clone(), *front, cx),
                Effect::AskDispatch { id, words, context } => self.ask_dispatch(*id, words, context, window, cx),
                Effect::AskFile { line, ask, route } => self.ask_file(line.clone(), *ask, *route),
                Effect::AskIdea { ask, text } => self.keep_idea(*ask, text, window, cx),
                Effect::AskTodo { ask, note, change } => self.ask_todo(*ask, note.as_deref(), change, window, cx),
                Effect::AskWarm => self.ask_warm(cx),
                Effect::SaveFeature { feature, on } => self.save_feature(*feature, *on),
                Effect::KeepAwake { .. } => self.keep_awake(),
                Effect::CurtainAsk { since } => self.curtain_ask(*since),
                Effect::CurtainFront => self.curtain_front(window, cx),
                Effect::CurtainLift { curtain, city } => self.curtain_lift(*curtain, city.clone(), cx),
                Effect::SaveCityLayers { layers } => self.save_city_layers(*layers),
                Effect::SaveCallMode { mode } => self.save_call_mode(*mode),
                Effect::SaveAwake { mode, unlocked } => self.save_awake(*mode, *unlocked),
                Effect::LanguagePlace { .. }
                | Effect::LanguageRead { .. }
                | Effect::LanguageAsk { .. }
                | Effect::LanguageAdds { .. }
                | Effect::LanguageRename { .. } => self.language_effect(effect),
                Effect::ConfigTsOn { .. }
                | Effect::ConfigTsOff
                | Effect::ConfigTsTry { .. }
                | Effect::ConfigTsReloaded { .. }
                | Effect::ConfigTsUndo
                | Effect::ConfigTsRun { .. }
                | Effect::ConfigTsCall { .. }
                | Effect::ConfigTsRows { .. }
                | Effect::ConfigTsPress { .. }
                | Effect::ConfigTsItem { .. }
                | Effect::ConfigTsAgain { .. }
                | Effect::ConfigTsItems { .. }
                | Effect::ConfigTsTagsRead { .. }
                | Effect::ConfigTsContext { .. }
                | Effect::ConfigTsTagsKeep { .. }
                | Effect::ConfigTsRepo { .. }
                | Effect::ConfigTsPins { .. }
                | Effect::ConfigTsKeyTaken { .. }
                | Effect::ConfigTsFailed { .. } => self.config_ts_effect(effect),
                Effect::SaveLanguageRepo { repo } => {
                    self.save_list(|| config::save_language_repo(repo));
                }
                Effect::SaveDesktopGrant { app, level } => {
                    if let Err(why) = config::save_desktop_grant(app, *level) {
                        self.broke(format!("{}{why}", Self::NOT_WRITTEN));
                    }
                }
                Effect::SaveRailReading { tree, city } => {
                    let both = [("rail_tree", *tree), ("rail_city", *city)];
                    self.save_list(|| both.iter().try_for_each(|(key, on)| config::save_value(key, &(*on).into())));
                }
                Effect::SaveRailApps { apps } => {
                    self.save_list(|| config::save_value("rail_apps", &serde_json::json!(apps)));
                }
                Effect::SaveWindowLayouts { app, layouts } => {
                    self.side_rail.saved = self.save_list(|| config::save_window_layouts(app, layouts));
                }
                Effect::Surge { over, windows } if self.side_rail.saved => self.side_rail_surge(*over, windows, cx),
                // The save it is of failed, and said so.
                Effect::Surge { .. } => {}
                Effect::SaveCurtainNoted => {
                    if let Err(why) = config::save_value("curtain_noted", &serde_json::json!(true)) {
                        self.broke(format!("{}{why}", Self::NOT_WRITTEN));
                    }
                }
                Effect::SaveTasksView { view } => {
                    if let Err(why) = config::save_value("tasks_view", &serde_json::json!(view)) {
                        self.broke(format!("{}{why}", Self::NOT_WRITTEN));
                    }
                }
                // The box's ✎: the capture key's capture, for the box. Only the user's ✎ asks.
                Effect::PenStart => {
                    if let Err(why) = self.capture_pane(None, Origin::User, window, cx) {
                        self.broke(why);
                    }
                }
                // Attach a file, from the box's + menu: only the user's choice asks.
                Effect::ComposeFiles => self.pick_files(window, cx),
                Effect::RunCommand { command } => self.run_command(*command, window, cx),
                // The user's Set it on an agent's proposal: read again at once, so the others waiting
                // say the file's value now. Not written: they stay as they are.
                Effect::WriteSetting { key, value } => {
                    let written = serde_json::from_str(value)
                        .map_err(|err| err.to_string())
                        .and_then(|value| config::save_value(key, &value));
                    match written {
                        Ok(()) => self.read_settings_now(true, window, cx),
                        Err(why) => {
                            self.broke(format!("{}{why}", Self::NOT_WRITTEN));
                            let lost = Action::SettingUnwritten { key: key.clone(), why };
                            self.dispatch(lost, Origin::System, window, cx);
                        }
                    }
                }
                Effect::SaveTheme { theme, light } => match config::save_theme(theme, *light) {
                    Ok(()) => self.read_settings_now(true, window, cx),
                    Err(why) => self.broke(format!("{}{why}", Self::NOT_WRITTEN)),
                },
                Effect::SaveHereLimit { most, was } => {
                    if let Err(why) = config::save_here_limit(*most) {
                        self.broke(format!("{}{why}", Self::NOT_WRITTEN));
                        let limits = ottospace_core::model::room::Limits { working: *was, ..self.model.limits };
                        self.model.update(Action::MaxRunning { limits }.sent_by(Origin::System));
                    }
                }
                Effect::SaveWorkersInterfaces { interfaces } => {
                    if let Err(why) = config::save_workers_interfaces(interfaces) {
                        self.broke(format!("{}{why}", Self::NOT_WRITTEN));
                    }
                }
                Effect::SaveProfileRule { profile, change } => {
                    if let Err(why) = config::save_profile_rule(profile, *change) {
                        self.broke(format!("{}{why}", Self::NOT_WRITTEN));
                    }
                }
                Effect::SpeechCompare(todo) => self.speech_compare_effect(todo, window, cx),
                Effect::SaveDefaultAgent { agent } => {
                    if let Err(why) = config::save_value("default_agent", &serde_json::json!(agent)) {
                        self.broke(format!("{}{why}", Self::NOT_WRITTEN));
                    }
                }
                // Later reads of the list look where the model now does (also after "Unlist?" is
                // answered); a file not written leaves them as the settings are.
                Effect::PickRepoFolder => self.pick_repo(window, cx),
                Effect::PickNotesFolder => self.pick_notes(window, cx),
                Effect::IdeaNew => self.new_idea(Axis::Right, None, window, cx),
                Effect::ProjectMake { area, name, title } => self.make_project(*area, name, title, window, cx),
                Effect::NoteArchive { path } => self.note_archive(path, window, cx),
                Effect::NoteSet { note, set } => self.note_set(note, set),
                Effect::TodoWrite { note, change } => self.todo_write(note, change, window, cx),
                Effect::TodoSuggested { revision, change } => self.todo_suggested(*revision, change, window, cx),
                Effect::NoteBack { from, to } => self.note_back(from, to),
                Effect::IdeaPromote { path, name } => self.idea_promote(path, name, window, cx),
                Effect::IdeaBack { note, idea } => self.idea_back(note, idea, window, cx),
                Effect::NoteTrash { path } => self.note_trash(path),
                Effect::AppletTrash { id } => self.applet_trash(id, window, cx),
                Effect::AuditDelete { task, name } => self.audit_delete(*task, name, cx),
                // Then read again.
                Effect::TrashRoutine { file } => {
                    match projects::trash(std::path::Path::new(file)) {
                        Ok(()) => self.routines.read_now(),
                        // No path in the toast: its words reach socket replies.
                        Err(_) => self.broke("Couldn't move the routine to the Trash".into()),
                    }
                }
                Effect::Clone { id, provider, remote, staging, dest, make_dir } => {
                    self.cloner.start(*id, *provider, remote.clone(), staging.clone(), dest.clone(), *make_dir)
                }
                Effect::CloneCancel { id } => self.cloner.cancel(*id),
                Effect::CookieSources { id, source } => self.cookie_sources(*id, source.clone()),
                Effect::CookieRead { id, sites, .. } => self.cookie_reader.read(*id, sites.clone()),
                Effect::CookieImportEnd => self.cookie_reader.end(),
                Effect::LocalAnswer { pane, id, answer } => self.web.local_answer(*pane, *id, *answer),
                Effect::LocalForget { pane } => self.web.local_forget(*pane),
                Effect::CookieWrite { id, profile, writes, .. } => self.cookie_write(*id, profile.as_deref(), writes),
                Effect::FactoryLog { file, entry } => self.factory_append(file, entry, window, cx),
                Effect::FactoryTag { watched, head, on } => self.land_tag(watched, head, *on),
                Effect::SaveProjects { kept } => {
                    if let Err(err) = config::save_projects(kept) {
                        self.error = Some(format!("projects.json: {err}"));
                    }
                }
                Effect::SaveEvidence { task, kept, gone } => {
                    if let Err(err) = config::save_evidence(*task, kept, gone) {
                        self.error = Some(format!("evidence: {err}"));
                    }
                }
                Effect::CheckEvidence { task, check } => self.check_evidence(*task, *check, window, cx),
                Effect::PaneRecord { pane, task } => self.record_begin(*pane, *task, window, cx),
                Effect::WebPaints { pane } => {
                    self.web.paints(*pane, self.web_seen(*pane));
                }
                Effect::PaneRecordEnd { pane, task, why } => self.record_end(*pane, *task, *why, cx),
                Effect::OpenEvidence { task, n } => self.open_evidence(*task, *n, window, cx),
                Effect::SaveFocus { kept } => {
                    if let Err(err) = config::save_focus(kept) {
                        self.error = Some(format!("focus.json: {err}"));
                    }
                }
                Effect::SaveRepos { dirs } => {
                    let said = self.error.take();
                    self.save_list(|| config::save_repos(dirs));
                    let failed = self.error.as_ref().is_some_and(|error| error.starts_with(Self::NOT_WRITTEN));
                    self.error = self.error.take().or(said);
                    if failed {
                        self.model.update(Action::SetRepoDirs { dirs: config::repo_dirs() }.sent_by(Origin::System));
                        self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
                    } else {
                        config::set_repo_roots(&self.model.repo_dirs);
                    }
                }
                Effect::OpenPr { url } if ottospace_core::prs::openable(url) => match std::env::var_os("OTTOSPACE_E2E")
                {
                    Some(_) => self.pr_opens += 1,
                    None => drop(ottospace_mac::meeting::open_url(url)),
                },
                Effect::OpenPr { .. } => {}
                Effect::WebLoad { pane, url } => self.web.load(*pane, url),
                Effect::WebGo { pane, step, user } => self.web.go(*pane, *step, *user),
                Effect::PageReload { pane } => self.page_reload(*pane, window, cx),
                Effect::AppletMake { make } => self.applet_make(make.clone(), window, cx),
                Effect::Design { id, job } => self.design_job(*id, job, window, cx),
                Effect::WorkerPairConfirm => self.pair_confirm(window, cx),
                Effect::WorkerPairCancel => self.pair_cancel(),
                Effect::WorkerForget(worker) => self.forget_worker(*worker),
                Effect::HostsRead { provider, by } => self.workers.hosts.list(provider.clone(), by.clone()),
                Effect::HostCreate { provider, by } => {
                    self.workers.hosts.act(Ask::Create(provider.clone()), by.clone());
                }
                Effect::HostDelete { host, by } => self.workers.hosts.act(Ask::Delete(host.clone()), by.clone()),
                Effect::HostEditor { host, by } => self.workers.hosts.act(Ask::Editor(host.clone()), by.clone()),
                Effect::HostAccess { host, runner, access } => {
                    if let Some(reach) = self.host_reach(host) {
                        self.workers.hosts.access((host.clone(), *runner, *access), reach);
                    }
                }
                Effect::HostVars { host, ask, does } => self.host_vars((host.clone(), *ask), does.clone(), window, cx),
                Effect::HostConnect { host } => self.host_connect(host.clone(), window, cx),
                Effect::WorkerJobDrop(task) => self.workers.jobs.drop_task(*task),
                Effect::WorkSend { task, worker, alias, dir, name } => {
                    self.work_send((*task, *worker), (alias, dir, name), window, cx);
                }
                Effect::TreesRead { worker, gone } => self.trees_read(*worker, gone.clone(), window, cx),
                Effect::WorkFetch { task, worker, job, dir, repo, root, name } => {
                    let (task, worker, listed) = (*task, *worker, self.model.repos.clone());
                    let [job, dir, repo, root, name] = [job, dir, repo, root, name].map(String::clone);
                    self.work_fetch(workers::back::Ask { task, worker, job, dir, repo, root, name, listed });
                }
                Effect::OpenWeb { url } => match std::env::var_os("OTTOSPACE_E2E") {
                    Some(_) => self.link_opens += 1,
                    None => drop(ottospace_mac::meeting::open_url(url)),
                },
                Effect::ReadBranches { repo } => worktree::start_branches(repo.clone(), self.branches.0.clone()),
                Effect::AddWorktree { repo, branch, path, root, fresh, there, restore, from } => {
                    let done = self.worktrees.0.clone();
                    // Only in the folder the settings name now, whatever the core was told.
                    let root = Some(root.clone()).filter(|root| config::worktrees_dir().as_ref() == Some(root));
                    let warm = config::live().warm_target.unwrap_or(true);
                    let (repo, branch, path, from) = (repo.clone(), branch.clone(), path.clone(), from.clone());
                    // The untracked files of `from` its handoff names go too.
                    let with = self.model.worktree_with(&path).to_vec();
                    worktree::start(repo, branch, path, root, *fresh, *there, *restore, (from, with), warm, done);
                }
                Effect::SaveHiddenSessions { hidden } => sessions::hidden_write(hidden),
                Effect::StopStray { group, started } => self.strays.stop(*group, *started),
                Effect::RoutineVerdictRead { task } => {
                    let run = self.model.tasks.get(*task);
                    let (text, report) = (run.and_then(routines::read_verdict), run.and_then(routines::report_found));
                    agents.push(Action::RoutineVerdict { task: *task, text, report });
                }
                Effect::DraftStatus { draft, from, to, status } => event_log::event(
                    "session_send",
                    serde_json::json!({ "draft": draft, "from": from, "to": to, "status": status }),
                ),
                Effect::OpenReport { task, report } => {
                    let path = self.model.tasks.get(*task).and_then(|run| routines::report_path(run, *report));
                    let path = path.map(|path| path.to_string_lossy().into_owned());
                    // A pane will open: in the run's own workspace, made if none, not the one on show.
                    let pane =
                        path.is_some() && (*report == ottospace_core::routines::Report::Markdown || self.web.running());
                    if pane {
                        users.push(Action::SpaceOpen { space: Owner::Task { id: *task } });
                    }
                    match (path, report) {
                        (Some(path), ottospace_core::routines::Report::Markdown) => users.push(Action::OpenFile {
                            path,
                            axis: Axis::Right,
                            beside: None,
                            reuse: true,
                            at: None,
                            owner: None,
                            tab: false,
                        }),
                        // A build that draws pages: in a pane of ours, as the user asked.
                        (Some(_), ottospace_core::routines::Report::Html) if self.web.running() => users
                            .push(Action::PageOpen { page: ottospace_core::model::web::Page::Report { task: *task } }),
                        (Some(_), ottospace_core::routines::Report::Html)
                            if std::env::var_os("OTTOSPACE_E2E").is_some() =>
                        {
                            self.report_opens += 1
                        }
                        (Some(path), ottospace_core::routines::Report::Html) => {
                            drop(ottospace_mac::meeting::open_in_browser(&path))
                        }
                        (None, _) => self.error = Some("the run's report is gone".into()),
                    }
                }
                Effect::SaveLaterArms { arms } => {
                    if let Err(err) = config::save_later_arms(arms) {
                        self.error = Some(format!("later.json: {err}"));
                    }
                }
                Effect::AppletMay { n, may } => self.applet_may(*n, *may, window, cx),
                Effect::AppletStop { app, repository, line } => self.applet_stop(app, repository.as_deref(), line),
                Effect::SaveAppletGrants { kept } => {
                    if let Err(err) = config::save_applet_grants(kept) {
                        self.error = Some(format!("apps.json: {err}"));
                    }
                }
                Effect::SaveRoutineArms { kept } => {
                    if let Err(err) = self.routines.save(kept) {
                        self.error = Some(format!("routines.json: {err}"));
                    }
                }
                Effect::RemoveWorktree { task, repo, path, branch, force } => {
                    let root = config::worktrees_dir();
                    worktree::start_remove(
                        *task,
                        repo.clone(),
                        path.clone(),
                        root,
                        (branch.clone(), *force),
                        self.removals.0.clone(),
                    );
                }
                Effect::LockWorktree { repo, path, lock } => {
                    worktree::start_lock(repo.clone(), path.clone(), *lock, self.locks.0.clone())
                }
                Effect::Notice { text } => (self.error, self.refused) = (Some(text.clone()), Some(text.clone())),
                Effect::Seal { task, closed } => self.seal_start(*task, *closed),
                Effect::ListenWrite { .. }
                | Effect::ListenOpen { .. }
                | Effect::ListenPauseStreams { .. }
                | Effect::ListenResumeStreams { .. }
                | Effect::ListenClose { .. } => self.listen_effect(effect, window, cx),
                Effect::MicOpen { .. } | Effect::MicClose { .. } | Effect::DictateType { .. } => {
                    self.dictate_effect(effect, window, cx)
                }
                Effect::Translate { pane, card, words, by } => {
                    self.dictate_translate(*pane, *card, words.clone(), by.clone(), window, cx)
                }
                Effect::NameTask { .. } | Effect::SummarizeNeeds { .. } | Effect::SummarizeTask { .. } => {
                    self.summarize_effect(effect, window, cx)
                }
                Effect::TypeCommand { pane, text } => self.dictate_type_command(*pane, text),
                Effect::SaveTranslate { yes } => self.dictate_save_translate(*yes),
                Effect::NoticeDismissed { kind } => self.notice_dismissed(*kind),
                Effect::Told { text } => self.told = Some((text.clone(), Instant::now())),
                Effect::Untold { text } => self.told = self.told.take().filter(|(told, _)| told != text),
                // A picture of the pane is asked for: the cursor's going scrolls the terminal to
                // its bottom, so it waits until the picture of what is on show is taken.
                Effect::Visual { pane, on: false } if self.snapshot_pending(*pane) => self.visual_after.push(*pane),
                Effect::Visual { pane, on } => {
                    if let Some(terminal) = self.terminals.get(pane) {
                        terminal.set_visual(*on);
                    }
                }
                Effect::Activate { id } => self.activate(id, window, cx),
                Effect::FillDisplay { on } => self.fill_display(*on, window, cx),
                Effect::Run { command } => self.run_command(*command, window, cx),
                Effect::ListFiles { folder } => self.list_files(folder),
                Effect::ListDir { pane, root, dir } => self.list_dir(*pane, root, dir),
                Effect::ExplorerChange { pane, root, change } => self.change_explorer(*pane, root, change),
                Effect::ExplorerMarks { pane, root } => self.read_explorer_marks(*pane, root),
                // Finder, only for the user's own menu: never a client's.
                Effect::Reveal { path } if self.input == Origin::User => cx.reveal_path(std::path::Path::new(path)),
                Effect::Reveal { .. } => {}
                Effect::OpenFileInBrowser { .. } if self.input != Origin::User => {}
                Effect::OpenFileInBrowser { path } => match std::env::var_os("OTTOSPACE_E2E") {
                    Some(_) => self.browser_opens += 1,
                    None => drop(ottospace_mac::meeting::open_in_browser(path)),
                },
                Effect::PressApp { pane, path, role, at, .. } => self.press_app(*pane, path, role, *at, window, cx),
                Effect::AxModeCheck { pid, check, attribute, count } => {
                    self.ax_mode_check(*pid, *check, *attribute, *count)
                }
                Effect::AxModeWrite { pid, attribute, on, settle_ms, animates_moves } => {
                    self.ax_mode_write(*pid, *attribute, *on, *settle_ms, *animates_moves)
                }
                Effect::HostWindow { bundle, name, title, into, launch } => {
                    let (bundle, name, title, into) = (bundle.clone(), name.clone(), title.clone(), *into);
                    let wanted = host_window::Wanted { bundle, name, title, into, launch: *launch };
                    if let Err(why) = self.host_window(wanted, window, cx) {
                        // A rebuilt tab's pane stays empty, and says why.
                        self.model.update(Action::Unfilled { pane: into, why: why.clone() }.sent_by(Origin::System));
                        if !unhosted.contains(&why) && notice::unhosted_on_bar(self.input) {
                            unhosted.push(why);
                        }
                    }
                }
                // Carried out with its pane's `Opened`, before the shell starts.
                Effect::HostClone { host, remote } => {
                    if let Some(reach) = self.host_reach(host) {
                        self.workers.hosts.clone_on(host.clone(), remote.clone(), reach);
                    }
                }
                Effect::HostOffers => self.cloner.offer(),
                Effect::HostSignCheck { host, ask } => {
                    if let Some(reach) = self.host_reach(host) {
                        self.workers.hosts.signed(host.clone(), *ask, reach);
                    }
                }
                Effect::History { .. }
                | Effect::HostSignIn { .. }
                | Effect::HostShell { .. }
                | Effect::EditFile { .. } => {}
                // Read again from the start: the next tick does (`sync_viewers`).
                Effect::ViewFile { pane } => {
                    self.diffs_held.remove(pane);
                    self.forget_viewer(*pane)
                }
                Effect::DiffAgain { pane } => self.diff_again(*pane),
                // A built-in's file as it runs now: never over one already there.
                Effect::AgentSeed { path, text } => {
                    let path = Path::new(path);
                    let _ = path.parent().map(std::fs::create_dir_all);
                    // Private, as `memory_write` makes a memory file: a seed's mode is kept by later saves.
                    use std::os::unix::fs::OpenOptionsExt;
                    let new = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path);
                    let _ = new.and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()));
                }
                Effect::AgentFront { path, sets } => {
                    if let Err(why) = editing::agent_front(path, sets) {
                        self.error = Some(format!("{path}: {why}"));
                        // The core took the pick as written: what the folder says wins back.
                        let dir = tags::agents_dir().map(|dir| dir.to_string_lossy().into_owned());
                        agents.push(Action::SetSavedAgents { saved: tags::saved_agents(), dir });
                    }
                }
                Effect::CommentQuote { pane, rows } => agents.extend(self.comment_quote(*pane, *rows)),
                Effect::CommentsAnchor { pane } => agents.extend(self.comments_anchor(*pane)),
                Effect::ThreadResolve { of, thread, resolved } => {
                    self.pr_threads.resolve(of.clone(), thread.clone(), *resolved)
                }
                Effect::StackFetch { root, stack, keep } => {
                    let roots = self.model.checkout_roots();
                    self.stack_fetcher.fetch(root.clone(), stack.clone(), keep.clone(), roots)
                }
                Effect::StackUpdate { root, branch, oid, head } => {
                    let roots = self.model.checkout_roots();
                    self.stack_fetcher.update(root.clone(), branch.clone(), oid.clone(), head.clone(), roots)
                }
                Effect::PrsRefresh { repo } => {
                    let of = self.model.repos.iter().find(|of| of.path == *repo);
                    let checkouts = of.map(|of| of.checkouts().into_iter().map(|c| (c.path, c.branch)).collect());
                    let files = self.model.city_prs_wanted().contains(repo);
                    if !checkouts.is_some_and(|checkouts| self.prs.refresh(repo.clone(), checkouts, files, now_ms())) {
                        agents.push(Action::PrsRefreshed { repo: repo.clone(), why: Some("it is not on github.com") });
                    }
                }
                Effect::ReviewPost { submission, left } => self.pr_threads.post(submission.clone(), left.clone()),
                Effect::ViewerScroll { pane, top } => self.viewer_scroll(*pane, *top, cx),
                Effect::MenuOpen { row } => {
                    // Its breadcrumb had no room: the `…` after it.
                    let row = match row {
                        MenuOf::Crumb(pane, at) if self.dots_at(row).is_none() => MenuOf::Crumb(*pane, at + 1),
                        row => row.clone(),
                    };
                    if self.dots_at(&row).is_some() {
                        self.open_row_menu(row, true, window, cx);
                    }
                }
                Effect::DiffFolded { pane, was, held } => self.diff_folded(*pane, was, *held, cx),
                Effect::IdeaDrop { file } => projects::drop_empty(Path::new(file)),
                Effect::SaveFile { file, text, save, expect, in_place, renames } => {
                    self.save_file(file, text.clone(), *save, *expect, [*in_place, *renames])
                }
                Effect::SaveClosed { writes } => self.save_closed(writes.clone()),
                Effect::ProgramEdited { ticket, end } => self.program_edited(*ticket, *end),
                Effect::ChooseFile { axis, new_tab } => self.choose_file(*axis, *new_tab, window, cx),
                Effect::Clip { text } => self.copy_text(text.clone(), None, Verb::Copied, cx),
                Effect::ListThemes => self.list_themes(window, cx),
                Effect::ApplyTheme { .. } | Effect::ReadTheme { .. } => {
                    self.theme_effects(std::slice::from_ref(effect))
                }
                Effect::ApplySettings { settings } => {
                    self.apply_features(settings);
                    apply_display_sync(window, settings.developer.display_sync());
                    agents.push(Action::BugRepo { facts: bug::repo_facts(settings) });
                    agents.extend(awake::from_settings(settings, &self.model.awake));
                    agents.extend(call_mode::from_settings(settings, &self.model.call_mode));
                    agents.push(Action::MaxRunning { limits: settings.max_running_tasks.unwrap_or_default() });
                    let layers = ottospace_core::city_layers::Layers::from_settings(settings);
                    agents.push(Action::CityLayers { layers });
                    config::set_live(settings.as_ref().clone())
                }
                // The text read at ⌘V, into the pane it was read for.
                Effect::TypeDrop { pane, text } => {
                    if let Some(terminal) = self.terminals.get(pane) {
                        terminal.paste(text);
                    }
                }
                Effect::Paste { pane } => {
                    let text = self.pasting.take().filter(|(at, _)| at == pane).map(|(_, text)| text);
                    if let (Some(terminal), Some(text)) = (self.terminals.get(pane), text) {
                        terminal.paste(&text);
                    }
                }
                // The user answered a program's ask to copy.
                Effect::CopyText { text } => self.clipboard.copy(text.clone(), cx),
                Effect::Yanked { pane, text } => self.copy_text(text.clone(), Some(*pane), Verb::Copied, cx),
                Effect::ForgetLayout => self.forget_layout(),
                Effect::CodeKeys => self.code_keys(window, cx),
                Effect::PanesKeys => self.side_rail_main_forward(cx),
                // An agent moved into a folder the list does not hold yet: a worktree just made.
                Effect::ReadRepos => {
                    self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
                }
                Effect::Snapshot { draft, material, pane } => self.ask_snapshot(draft, *material, *pane),
                Effect::CommentOverlay { on } => self.comment_overlay(*on, cx),
                Effect::CommentRead { window: id, pid, read } => self.comment_read(*id, *pid, *read, window, cx),
                Effect::CommentPicture { chat, window: id, size, rect, note } => {
                    self.comment_picture(chat, *id, *size, *rect, note, window, cx)
                }
                Effect::CommentShot { draft, material, window: id, size } => {
                    self.comment_shot(draft, *material, *id, *size, window, cx)
                }
                Effect::CaptureDropped { draft, material } => self.drop_capture(draft, *material),
                Effect::CaptureKept { draft, dir, brief } => self.keep_capture(draft, dir, brief, cx),
                Effect::NoteKept { dir, brief } => self.keep_note(dir, brief),
                Effect::BugDropped { word } => self.bug_dropped(word),
                Effect::BugFiled { word, dir, blank, brief } => self.bug_file(word, dir, blank, brief, cx),
                Effect::Quit => {
                    // A moment later, so a socket `quit` gets its reply first; one still held for
                    // a frame goes now.
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(Duration::from_millis(100)).await;
                        let _ = this.update_in(cx, |this, window, cx| this.settle(true, window, cx));
                        let _ = cx.update(|_, cx| cx.quit());
                    })
                    .detach();
                }
                Effect::Live(id) => {
                    self.went_live += 1;
                    let (geo, keep) = self.pane_geo(window, cx);
                    if let Some(hosted) = self.hosted.get_mut(id) {
                        trace::record("unpark", serde_json::json!({ "pane": id, "window": hosted.window_id }));
                        hosted.pause();
                        hosted.bring_up(keep, &geo);
                    }
                    // After the blocking stop and AX calls: the activation they delay is still ignored.
                    self.live_since = Some(Instant::now());
                }
            }
        }
        if asked {
            self.error = (!unhosted.is_empty()).then(|| unhosted.join("; "));
        }
        // The app wrote `settings.json`: the toast speaks of the file as written.
        let wrote =
            effects.iter().any(|effect| matches!(effect, Effect::SaveRepos { .. } | Effect::SaveTasksView { .. }));
        if wrote {
            self.read_settings_now(true, window, cx);
        }
        for news in agents {
            self.dispatch(news, Origin::System, window, cx);
        }
        for action in users {
            self.dispatch(action, Origin::User, window, cx);
        }
    }

    /// Asks the reader what the tags of the line in the new-task box may name. Agents and skills
    /// are read when the box opens and when the line's `>repo` changes; paths for every line.
    fn ask_tags(&mut self, line: String, typing: Option<String>) {
        let repo = self.model.compose_repo();
        let names = self.tags_repo.as_ref() != Some(&repo);
        self.tags_repo = Some(repo.clone());
        if let Some(reader) = &self.tags {
            reader.ask(tags::Job { call: 0, line, typing, repo, names });
        }
    }

    /// Takes in what the reader has read since: for the box (the core drops an answer for a line
    /// that has changed since), and for the socket calls that waited for it.
    fn take_tags(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Before the lines read with them: an `@name` of a saved agent starts what its file says now.
        if let Some((saved, memories, machines)) = self.tags.as_ref().and_then(tags::Reader::take_saved) {
            let dir = tags::agents_dir().map(|dir| dir.to_string_lossy().into_owned());
            self.dispatch(Action::SetSavedAgents { saved, dir }, Origin::System, window, cx);
            self.dispatch(Action::SetAgentMemories { memories, machines }, Origin::System, window, cx);
        }
        let read = self.tags.as_ref().map(tags::Reader::take).unwrap_or_default();
        for tags::Read { call, line, typing, names, paths, entries, repo } in read {
            if call == 0 {
                // Read in a repository the box's picker has since left: another read is on its way.
                if repo != self.model.compose_repo() {
                    continue;
                }
                let known = Action::SetKnown { line, typing, names, paths, entries };
                self.dispatch(known, Origin::System, window, cx);
                cx.notify();
                continue;
            }
            if let Some(asked) = self.remote.filed(call) {
                // Read too late: the device was told 503 and may ask again, so nothing is filed.
                if !asked.expired() {
                    let known = compose::Known { names: names.unwrap_or_default(), paths, entries: Vec::new() };
                    self.remote_filed(asked.reply, line, known, window, cx);
                }
                continue;
            }
            if let Some(at) = self.ask_filing.iter().position(|(number, ..)| *number == call) {
                let (_, ask, route) = self.ask_filing.remove(at);
                let known = compose::Known { names: names.unwrap_or_default(), paths, entries: Vec::new() };
                let filed = Action::TaskFromLine { line, known, open: false, body: None, by: None };
                self.dispatch(filed, Origin::System, window, cx);
                // The new task, for the ask it came from: its run is kept there.
                if let Some(task) = self.model.line_filed() {
                    self.dispatch(Action::AskTaskFiled { ask, task }, Origin::System, window, cx);
                }
                // Started now, unless the user said later; on the worker they sent it to.
                self.dispatch(Action::AskRouted { route }, Origin::System, window, cx);
                cx.notify();
                continue;
            }
            let Some(at) = self.filing.iter().position(|(number, _, _)| *number == call) else { continue };
            let (_, filing, reply) = self.filing.remove(at);
            let known = compose::Known { names: names.unwrap_or_default(), paths, entries: Vec::new() };
            let before = self.model.tasks.list.len();
            // `task_new` with `open`: whether the task's tabs are now on show. A client's new task
            // has none: only the user links a tab to a task.
            let mut opened = None;
            let refused = match filing {
                Filing::Line { open, body, by, suggest } => {
                    // A machine is only suggested: no client routes a task (plan rule 7). Checked
                    // with the names just read, as the line is filed.
                    let suggest = match suggest.map(|name| self.model.suggest_check(&line, &name, &known)) {
                        Some(Err(why)) => {
                            let _ = reply.send(control::error(&why));
                            continue;
                        }
                        checked => checked.and_then(Result::ok),
                    };
                    self.dispatch(Action::TaskFromLine { line, known, open, body, by }, Origin::Socket, window, cx);
                    // Where its agent would have it run: a chip the user picks, never a move.
                    if let (Some(machine), Some(task)) = (suggest, self.model.line_filed()) {
                        self.dispatch(Action::TaskSuggest { task, machine }, Origin::Socket, window, cx);
                    }
                    opened = open.then(|| {
                        self.model.tasks.list.get(before).is_some_and(|t| self.model.tab_task() == Some(t.id))
                    });
                    "the line has no title".to_string()
                }
                Filing::Task { title, priority, state, tab, assign } => {
                    // Only the skills its agent's runner loads: `agent`'s, else the default's.
                    let agent = assign.agent.as_deref().and_then(|agent| compose::agent(&known.names, agent));
                    let names = known.names.loaded(self.model.agent_runner(agent.as_deref()));
                    match compose::unknown(&names, assign.agent.as_deref(), &assign.skills) {
                        Some(name) => format!(
                            "`{name}` is not an agent or a skill this Taloplex knows; `agent` and `skills` take the names `task_new` completes"
                        ),
                        None => {
                            // As they are spelled where they were read, as `task_new` keeps them.
                            let agent = assign.agent.map(|agent| compose::agent(&known.names, &agent).unwrap_or(agent));
                            let spell = |given: String| names.skill(&given).cloned().unwrap_or(given);
                            let skills = assign.skills.into_iter().map(spell).collect();
                            let assign = Assign { agent, skills, ..assign };
                            self.dispatch(
                                Action::TaskAdd { title, priority, state, tab, assign },
                                Origin::Socket,
                                window,
                                cx,
                            );
                            String::new()
                        }
                    }
                }
            };
            // The new task, so the caller has its id.
            let message = match self.model.tasks.list.get(before) {
                Some(task) => {
                    let mut message = serde_json::json!({ "ok": true, "task": task });
                    if let Some(opened) = opened {
                        message["opened"] = serde_json::json!(opened);
                    }
                    message.to_string()
                }
                None => control::error(&refused),
            };
            let _ = reply.send(message);
            cx.notify();
        }
    }

    /// Writes task `id`'s agent's checked note and keeps it: the reply, or why it did not land.
    fn memory_save(
        &mut self,
        id: TaskId,
        save: ottospace_core::model::memory::Save,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let text = memory_write(Path::new(&save.path), &save.agent, &save.op)?;
        self.dispatch(Action::AgentMemory { id, text, machine: save.machine }, Origin::Socket, window, cx);
        let memory = match save.machine {
            true => serde_json::json!({ "machine": save.agent }),
            false => serde_json::json!({ "agent": save.agent, "section": save.op.section }),
        };
        Ok(serde_json::json!({ "ok": true, "memory": memory }).to_string())
    }

    /// How many tasks of `by`'s agent wait to be filed.
    fn filing_by(&self, by: TaskId) -> usize {
        self.filing
            .iter()
            .filter(|(_, filing, _)| matches!(filing, Filing::Line { by: Some(id), .. } if *id == by))
            .count()
    }

    /// Files a task for a socket call, or an agent on a worker (`workers::query`), once the reader has read what its tags may name: the
    /// reply waits for that, the window does not.
    fn file_when_read(&mut self, filing: Filing, line: String, reply: Sender<String>) {
        let Some(reader) = &self.tags else {
            return drop(reply.send(control::error("tags cannot be read: the reader did not start")));
        };
        self.calls += 1;
        let repo = self.model.draft_repo(&line);
        reader.ask(tags::Job { call: self.calls, line, typing: None, repo, names: true });
        self.filing.push((self.calls, filing, reply));
    }

    /// A task Ask's dispatcher filed (`Effect::AskFile`): filed once the reader has read its tags.
    fn ask_file(&mut self, line: String, ask: u64, route: u64) {
        let Some(reader) = &self.tags else {
            return self.broke("Ask's task was not filed: tags cannot be read, the reader did not start".into());
        };
        self.calls += 1;
        let repo = self.model.draft_repo(&line);
        reader.ask(tags::Job { call: self.calls, line, typing: None, repo, names: true });
        self.ask_filing.push((self.calls, ask, route));
    }

    /// Reads `settings.json` again once a change to it has held for one look: a file an editor
    /// is still writing, or has briefly renamed away, is not read. macOS's light or dark too.
    fn watch_settings(&mut self, window: &Window, cx: &mut Context<Self>) {
        let light = themes::system_light();
        if light != self.model.system_light() {
            self.dispatch(Action::SystemLook { light }, Origin::System, window, cx);
        }
        let now = config::settings_stamp();
        let held = now == self.settings_looked;
        self.settings_looked = now;
        if held {
            self.read_settings_now(false, window, cx);
        }
    }

    /// Reads `settings.json` into the core if it changed since the last read. Gone: as at a
    /// start with no file, the defaults. `written`: the app has just written it.
    fn read_settings_now(&mut self, written: bool, window: &Window, cx: &mut Context<Self>) {
        let now = config::settings_stamp();
        if now == self.settings_read || config::get().home.is_none() {
            return;
        }
        let text = match now {
            Some(_) => match config::settings_text() {
                Some(text) => text,
                None => return,
            },
            None => String::new(),
        };
        (self.settings_looked, self.settings_read) = (now, now);
        drop(self.dispatch(Action::SettingsRead { text, written }, Origin::System, window, cx));
        cx.notify();
    }

    /// Open Settings: `settings.json` in the editor in a tab of its own, made `{}` first if there is none.
    pub(crate) fn edit_settings(&mut self, window: &Window, cx: &mut Context<Self>) {
        match config::settings_file() {
            Ok(file) => {
                let file = file.to_string_lossy().into_owned();
                self.dispatch(Action::EditSettings { file }, self.input, window, cx);
            }
            Err(why) => self.error = Some(why),
        }
        cx.notify();
    }

    /// The global return key: take the keyboard back from a live app, and bring ottospace to the
    /// front from wherever the user is.
    fn return_to_ottospace(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::Leave, self.input, window, cx);
        // A test run never takes the user's front window.
        if std::env::var_os("OTTOSPACE_E2E").is_none() {
            cx.activate(true);
        }
    }

    /// The user's modifier changes: a double ⌘ says anything (Ask), from any app or ottospace's
    /// own window. Saying never brings ottospace forward.
    fn modifier_changes(&mut self, changes: Vec<double_cmd::Flags>, window: &Window, cx: &mut Context<Self>) {
        let taps = self.cmd_taps.run(changes);
        for _ in 0..taps {
            self.double_cmds += 1;
            self.key_used(Binding::SayAnything);
            self.dictate_say(now_ms(), window, cx);
        }
    }

    /// Answers queued control-socket calls. Each reply is the state after the call.
    fn serve_control(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.settle(false, window, cx);
        // What a request reaches through a shared method (`open_app`, a click) is the client's too.
        self.with_origin(Origin::Socket, |this| this.serve_calls(window, cx));
        self.served = None;
    }

    /// After a tick: what the next must look at (`cadence`). Busy: something moves, or waits for
    /// what no event announces. Slow: a look with no event of its own. Due: the next write or read.
    fn load(&self, cx: &App) -> cadence::Load {
        let model = &self.model;
        let now = now_ms();
        let clip = model.clip.as_ref().filter(|clip| clip.pane.is_some());
        let talk = model.talk.as_ref().filter(|talk| talk.open);
        let busy = !self.hosted.is_empty()
            || !self.launching.is_empty()
            || !self.settling.is_empty()
            || !self.filing.is_empty()
            || !self.ask_filing.is_empty()
            || self.model.ask_bar().is_some()
            || self.side_rail_busy()
            || self.remote.filing()
            || !self.pending.is_empty()
            || !self.held_effects.is_empty()
            || self.dragging.is_some()
            || cx.has_active_drag()
            || model.sneak.is_some()
            // Its pointer is polled: no event says it moved over another app.
            || model.comment.is_some()
            || model.row_menu().is_some()
            || model.agent.menu.is_some()
            || clip.is_some_and(|clip| now.saturating_sub(clip.at) < clip::PULSE_MS + 100)
            || self.toast.moves()
            || self.notice_changed()
            || talk.is_some_and(|talk| model.agent_runs(&talk.task))
            || self.stall.watching()
            || !self.drawer.native.is_empty()
            || !self.drawer.stopping.is_empty()
            || model.calendar.on && (self.timeline.pulse || self.timeline.sliding)
            || self.curtain_seeks();
        // An app hosted once: its new windows are adopted, its panes all gone or not.
        let slow = !self.terminals.is_empty()
            || !self.known.is_empty()
            || config::get().home.is_some()
            || model.calendar.on
            || model.inspector.is_some()
            || matches!(model.sidebar(), Some(Section::Repos | Section::Tasks))
            || talk.is_some()
            || !model.seeking().is_empty()
            || model.listen_shown()
            || model.fill_display
            || self.notice_shown().is_some()
            // Under the Curtain: another app in front, or another Space, with no event of ours.
            || model.curtain.is_some();
        // In the loop's ms: a time of the wall clock, or an instant.
        let (ms, instant) = (loop_ms(), Instant::now());
        let wall = |at: u64| ms + at.saturating_sub(now);
        let soon = |at: Instant| ms + at.saturating_duration_since(instant).as_millis() as u64;
        // A save only while one is written; a card's time only while it runs.
        let layout = self.kept_layout.next_write();
        let keys = self.kept_keys.due.filter(|_| self.kept_keys.writing);
        let instants = [
            layout,
            keys,
            self.toast.next_look(),
            self.unsaved_texts.due,
            self.task_store.due,
            self.config_ts.follows.due,
        ];
        let walls = [
            self.config_ts.items_at,
            self.config_ts.tags_at,
            model.next_due(),
            self.sessions.as_ref().and_then(sessions::Poller::next_ask),
        ];
        let due = instants.into_iter().chain([self.viewers_due(), self.rail_links_due()]).flatten().map(soon);
        let due = due.chain(walls.into_iter().flatten().map(wall)).min();
        cadence::Load { busy, slow, due }
    }

    /// The displays, told to the core at start, when the main window changes display, and after
    /// a change: one gone at once, one new after 1 s of quiet, so no window opens on a display
    /// still in flux. A test run's made-up list stands for them from its first (`displays_set`).
    fn watch_displays(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.displays_made_up {
            return;
        }
        // By number, cheaply each tick; its UUID only when told.
        let on = window.display(cx).map(|d| u32::from(d.id()));
        let moved = self.displays_told.is_some() && on != self.displays_on;
        if !(self.displays_told.is_none() || self.displays_changed.is_some() || moved) {
            return;
        }
        self.displays_on = on;
        // Under the Curtain a new display is covered at once, not after the change settles.
        let settled = self.model.curtain.is_some()
            || self.displays_changed.is_none_or(|at| at.elapsed() >= Duration::from_secs(1));
        let mut list = display::list();
        if !settled {
            let known: Vec<String> =
                self.displays_told.iter().flat_map(|(told, _)| told.iter().map(|d| d.uid.clone())).collect();
            list.retain(|d| known.contains(&d.uid));
        }
        if settled {
            self.displays_changed = None;
        }
        let told = (list, on.and_then(display::uuid));
        if self.displays_told.as_ref() != Some(&told) {
            self.displays_told = Some(told.clone());
            let (displays, main) = told;
            self.dispatch(Action::SetDisplays { displays, main }, Origin::System, window, cx);
        }
    }

    /// A resize is how the user mends a frozen window: what the window did last, as of the resize,
    /// tells one that stopped drawing (keys came, nothing presented) from one whose keys never
    /// reached GPUI's view (`app_key_ms` well under `key_ms`).
    fn note_resize(&mut self, window: &mut Window, _: &mut Context<Self>) {
        let now = Instant::now();
        let size = window.viewport_size();
        let origin = window.bounds().origin;
        let origin = (f32::from(origin.x), f32::from(origin.y), f32::from(size.width), f32::from(size.height));
        // Moved, its size the same: a resize from the left or top edge moves its origin too.
        let moved = self
            .origin
            .replace(origin)
            .is_some_and(|was| (was.0, was.1) != (origin.0, origin.1) && (was.2, was.3) == (origin.2, origin.3));
        if !self.resizes.resized(now, (f32::from(size.width), f32::from(size.height))) {
            if moved {
                freeze::mended(freeze::Why::Moved, self.freeze_sample(window, now));
            }
            return;
        }
        freeze::mended(freeze::Why::Resized, self.freeze_sample(window, now));
        let facts = window.frame_facts();
        let ago = |at: Option<Instant>| at.map(|at| now.saturating_duration_since(at).as_millis() as u64);
        // SAFETY: GPUI's own view, on the main thread.
        let shown = ns_view(window).is_some_and(|view| unsafe { ottospace_mac::window::visible(view) });
        event_log::event(
            "resized",
            serde_json::json!({
                "render_ms": ago(self.rendered_at), "present_ms": ago(facts.and_then(|f| f.presented)),
                "step_ms": ago(facts.and_then(|f| f.stepped)), "key_ms": ago(facts.and_then(|f| f.key_down)),
                "app_key_ms": ago(ottospace_mac::app_input::last()), "link": facts.map(|f| u8::from(f.link)),
                "visible": u8::from(shown), "key": u8::from(window.is_window_active()),
            }),
        );
    }

    /// The window now, for the freeze history (`freeze`).
    fn freeze_sample(&self, window: &Window, now: Instant) -> freeze::Sample {
        let facts = window.frame_facts().unwrap_or_default();
        let view = ns_view(window);
        // SAFETY: GPUI's own view, on the main thread.
        let visible = view.is_some_and(|view| unsafe { ottospace_mac::window::visible(view) });
        let responder = view.is_some_and(|view| unsafe { ottospace_mac::window::first_responder(view) });
        let wants = self.seq > self.drawn_seq || !self.settling.is_empty() || self.output || window.wants_frame();
        let age = |at| freeze::age(at, now);
        let mut sample = freeze::Sample {
            t: freeze::now(),
            renders: self.renders,
            steps: facts.steps,
            handed: facts.handed,
            shown: facts.shown,
            dropped: facts.dropped,
            no_drawable: facts.no_drawable,
            drawable_wait_us: facts.drawable_wait_us,
            shown_ms: age(facts.shown_at),
            step_ms: age(facts.stepped),
            key_ms: age(facts.key_down),
            app_key_ms: age(ottospace_mac::app_input::last()),
            app_click_ms: age(ottospace_mac::app_input::last_click()),
            wants: u8::from(wants),
            visible: u8::from(visible),
            key: u8::from(window.is_window_active()),
            responder: u8::from(responder),
            link: u8::from(facts.link),
            mode: freeze::main_mode(),
            ..freeze::Sample::default()
        };
        freeze::page_ages(&mut sample);
        sample
    }

    /// Each tick: after a change of the displays, or while the shown window has something to draw
    /// and draws nothing, GPUI is kicked to draw again (`stall`). The tick is a timer, not a
    /// frame: it goes on when frames stop.
    fn watch_frames(&mut self, window: &mut Window, cx: &App) {
        let now = Instant::now();
        if display::take_change() {
            self.displays_changed = Some(now);
            self.stall.displays_changed(now);
            self.city_painter.displays_changed(now);
            trace::record("displays", serde_json::json!({ "count": display::all().len() }));
            event_log::event("displays", displays());
        }
        // The display the window is on, by number: said when it changes.
        let on = window.display(cx).map(|d| u32::from(d.id()));
        if on != self.on_display {
            self.on_display = on;
            let size = on.map(|id| size_of(display::bounds(id)));
            event_log::event("window_display", serde_json::json!({ "display": on, "size": size }));
        }
        // GPUI's own too: a page's paint, a hover, an animation or a scene not presented owes a frame.
        let wants = self.seq > self.drawn_seq || !self.settling.is_empty() || self.output || window.wants_frame();
        // SAFETY: GPUI's own view, on the main thread.
        let shown = ns_view(window).is_some_and(|view| unsafe { ottospace_mac::window::visible(view) });
        // Said when either changes: a window that froze shows whether macOS hid it or took its keys.
        // 1 or 0: a bug report keeps a line's numbers only.
        let key = window.is_window_active();
        if self.window_seen != Some((shown, key)) {
            if key && self.window_seen.is_some_and(|(_, was)| !was) {
                freeze::mended(freeze::Why::Key, self.freeze_sample(window, now));
            }
            self.window_seen = Some((shown, key));
            let (visible, key) = (u8::from(shown), u8::from(key));
            event_log::event("window_state", serde_json::json!({ "visible": visible, "key": key }));
            watchdog::shown(shown);
        }
        let size = window.viewport_size();
        self.resizes.seed(now, (f32::from(size.width), f32::from(size.height)));
        // Only the workspace window's keys count for `resized`.
        // SAFETY: GPUI's own view, on the main thread.
        if let Some(view) = ns_view(window) {
            ottospace_mac::app_input::watch(unsafe { ottospace_mac::window::number(view) });
        }
        if freeze::due(freeze::now()) {
            freeze::record(self.freeze_sample(window, now));
        }
        // Frames handed to Metal, not renders: a page's paint renders at once (`window.draw`), so a
        // dead display link that presents none would pass for drawing. Renders where GPUI says none.
        let facts = window.frame_facts();
        self.typing_log.borrow_mut().tick(now, facts.as_ref().and_then(|f| f.shown_at), false);
        let presents = facts.map_or(self.renders, |facts| facts.handed);
        match self.stall.check(now, presents, wants, shown) {
            stall::Verdict::Nothing => {}
            stall::Verdict::HiddenWait => {
                if let Some(n) = self.hidden_log.stall(now) {
                    event_log::event("hidden_wait", serde_json::json!({ "key": u8::from(key), "n": n }));
                }
            }
            stall::Verdict::Kick { stalled, first } => {
                let stalled = stalled.map(|waited| waited.as_millis() as u64);
                trace::record("redraw", serde_json::json!({ "stalled_ms": stalled, "first": first }));
                // A stall once, as it starts; not each kick after it, nor those after a display change.
                if let Some(n) = first.then(|| self.stall_log.stall(now)).flatten() {
                    event_log::event("stall", serde_json::json!({ "stalled_ms": stalled, "n": n }));
                }
                // SAFETY: GPUI's own view, on the main thread, in a timer's update: GPUI holds no
                // lock of its window here.
                // Counted only when GPUI's handlers were there to take it.
                if ns_view(window).is_some_and(|view| unsafe { ottospace_mac::window::redraw(view) }) {
                    self.redraws += 1;
                }
                window.refresh();
            }
            stall::Verdict::Recovered { kicks, lasted } => {
                let lasted = lasted.as_millis() as u64;
                trace::record("redrawn", serde_json::json!({ "kicks": kicks, "lasted_ms": lasted }));
                if let Some(n) = self.stall_log.redrawn() {
                    event_log::event("redrawn", serde_json::json!({ "kicks": kicks, "lasted_ms": lasted, "n": n }));
                }
            }
        }
    }

    /// Replies with the state. In a test run, not before a frame has drawn every action so far,
    /// so the bounds in the reply are of the new layout, never the one before it.
    /// `caller`: a task's agent's is without the text of terminals not its own (`withhold`).
    fn answer(&mut self, reply: Sender<String>, caller: Caller, window: &Window, cx: &mut Context<Self>) {
        self.swap_origin(self.input);
        let own = self.served.take().flatten();
        if self.settles && (self.drawn_seq < self.seq || self.toast.moves() || self.notice_changed()) {
            self.settling.push((Instant::now(), reply, caller, own));
            cx.notify();
        } else {
            let mut state = self.state(window, cx);
            self.withhold(&mut state, caller, own.as_ref());
            let _ = reply.send(state.to_string());
        }
    }

    /// Sends the held replies once the last frame drew every action so far: the state they
    /// carry is the current one, so an action since their own must be drawn too. One that
    /// waited `SETTLE_LIMIT`, or all of them with `now` (the app quits), goes as it is, marked
    /// `"stale":true` if undrawn: the window drew no frame (hidden, or stuck).
    fn settle(&mut self, now: bool, window: &Window, cx: &mut Context<Self>) {
        // Nor while the toast comes or goes: its rects are of it at rest.
        let drawn = self.drawn_seq >= self.seq && !self.toast.moves() && !self.notice_changed();
        let (due, waiting) = std::mem::take(&mut self.settling)
            .into_iter()
            .partition(|(since, ..)| drawn || now || since.elapsed() >= SETTLE_LIMIT);
        self.settling = waiting;
        for (since, reply, caller, own) in due {
            let mut state = self.state(window, cx);
            self.withhold(&mut state, caller, own.as_ref());
            if !drawn {
                state["stale"] = serde_json::json!(true);
                let fields = serde_json::json!({ "what": "settle", "seq": self.seq, "drawn": self.drawn_seq });
                trace::record("timeout", fields);
            }
            state["frame"]["waited_ms"] = serde_json::json!(since.elapsed().as_millis() as u64);
            let _ = reply.send(state.to_string());
        }
    }

    /// Takes from a task's agent's `state` what `capture` refuses it: the text of terminals outside its
    /// workspace, and of other conversations' terminal views; from every client's, a terminal's the user
    /// set Off. Each says `withheld`. `own`: the line the request answered left, if any.
    fn withhold(&self, state: &mut serde_json::Value, caller: Caller, own: Option<&Notice>) {
        let blank = |terminal: &mut serde_json::Value| {
            terminal["lines"] = serde_json::json!([]);
            terminal["selection"] = serde_json::Value::Null;
            terminal["styled"] = serde_json::Value::Null;
            terminal["withheld"] = serde_json::json!(true);
        };
        for id in self.terminals.keys().filter(|id| self.model.pane_reads(**id, caller).is_err()) {
            state["terminals"].get_mut(id.to_string()).map(blank);
            // Its header names the program it runs, arguments and all.
            state["titles"].get_mut(id.to_string()).map(serde_json::Value::take);
        }
        if self.model.apart_hands(caller).is_err() {
            self.withhold_apart(state, caller, own);
        }
        // Each terminal's level as this task's agent has it: See in one another task's opened.
        if let Caller::Task(_) = caller {
            for id in self.terminals.keys() {
                if let Some(grant) = state["state"]["agent_mode"]["panes"].get_mut(id.to_string()) {
                    grant["level"] = serde_json::json!(self.model.terminal_level(*id, caller));
                }
            }
        }
        let own = |subject: &ottospace_core::talk::Subject| matches!(caller, Caller::Task(task) if subject.task() == Some(task));
        if caller == Caller::Anyone {
            return;
        }
        for subject in self.drawer.agents.keys().filter(|subject| !own(subject)) {
            state["drawer"]["agents"].get_mut(talk::key(subject)).map(blank);
        }
    }

    /// Another member's panes, while `caller`'s call works apart: that they are there, and no more.
    fn withhold_apart(&self, state: &mut serde_json::Value, caller: Caller, own: Option<&Notice>) {
        use serde_json::Value;
        let hidden = self.model.apart_panes(caller);
        // Rows of what is in one, or of its agent's session, wherever they are listed.
        let shown = |row: &Value| {
            let of = |key: &str| row[key].as_str();
            !hidden.iter().any(|id| row["pane"] == *id)
                && (of("runner").zip(of("id")))
                    .is_none_or(|(runner, id)| self.model.apart_session(runner, id, caller).is_ok())
        };
        fn keep(value: &mut Value, shown: &impl Fn(&Value) -> bool) {
            match value {
                Value::Array(rows) => {
                    rows.retain(shown);
                    rows.iter_mut().for_each(|row| keep(row, shown));
                }
                // One alone too: the last copy (`clip`), the inspector.
                Value::Object(fields) => {
                    fields.values_mut().for_each(|field| match field.is_object() && !shown(field) {
                        true => *field = Value::Null,
                        false => keep(field, shown),
                    })
                }
                _ => {}
            }
        }
        let focus = state["focus"].take();
        keep(state, &shown);
        // Where the keyboard is: an id, as `state.focused`.
        state["focus"] = focus;
        // The last copy, of a pane closed since: whose it was is not known.
        if self.model.clip.as_ref().is_some_and(|clip| clip.pane.is_none_or(|id| self.model.pane(id).is_none())) {
            state["state"]["clip"] = Value::Null;
        }
        for pane in state["state"]["panes"].as_array_mut().into_iter().flatten() {
            if let Some(id) = hidden.iter().find(|id| pane["id"] == **id) {
                *pane = serde_json::json!({ "id": id, "withheld": true });
            }
        }
        let by_pane = ["/titles", "/viewers", "/explorers", "/reviews", "/hosted", "/crop", "/shown", "/act_rects"];
        let in_state = ["/state/viewers", "/state/recordings", "/state/copy_asks", "/state/slots"];
        for of in by_pane.into_iter().chain(in_state) {
            if let Some(of) = state.pointer_mut(of).and_then(Value::as_object_mut) {
                hidden.iter().for_each(|id| drop(of.remove(&id.to_string())));
            }
        }
        for of in ["/state/copy_always", "/state/edited"] {
            if let Some(of) = state.pointer_mut(of).and_then(Value::as_array_mut) {
                of.retain(|id| !hidden.iter().any(|hidden| *id == *hidden));
            }
        }
        // Nor what another films of the user's.
        for (pane, film) in &self.model.recordings {
            if self.model.apart_task(film.task, caller).is_err() {
                state["state"]["recordings"].as_object_mut().map(|of| of.remove(&pane.to_string()));
            }
        }
        // The `^` list names panes.
        if state["compose_menu"]["mark"] == "^" {
            state["compose_menu"] = Value::Null;
        }
        if self.model.status_pane().is_some_and(|pane| hidden.contains(&pane.id)) {
            state["status_bar"]["place"] = Value::Null;
        }
        // What was said last names files, panes and tasks of whoever's step said it: this request's own alone.
        state["toast"] = Value::Null;
        state["notice"] = serde_json::json!(own.map(Notice::public_text));
        state["notice_level"] = serde_json::json!(own.map(Notice::level));
        // Its lines name what runs in each workspace's terminals.
        if let Some(usage) = state.pointer_mut("/status_bar/usage").and_then(Value::as_object_mut) {
            usage.extend(["heaviest", "busiest"].map(|lines| (lines.to_string(), Value::Null)));
        }
        if self.model.apart_typing(caller) {
            (state["field"], state["state"]["mark_input"]) = (Value::Null, Value::Null);
        }
    }

    fn serve_calls(&mut self, window: &Window, cx: &mut Context<Self>) {
        let calls: Vec<Call> = self.control.iter().flat_map(|rx| rx.try_iter()).collect();
        for Call { request, reply, pass, client } in calls {
            self.swap_origin(self.input);
            self.served = Some(None);
            if let Some(why) = control::test_refusal(&request, std::env::var_os("OTTOSPACE_E2E").is_some()) {
                let _ = reply.send(control::error(why));
                continue;
            }
            let caller = self.caller(pass.as_ref());
            if let Err(why) = control::apart(&request, caller, &self.model) {
                let _ = reply.send(control::error(&why));
                continue;
            }
            // A test's `"as":"user"`: the event is the user's, and nothing kept from a client applies.
            let sender = |by: &Option<control::By>| by.map_or(Origin::Socket, |control::By::User| Origin::User);
            // Keys go through GPUI's own dispatch, after this update: their handlers update `self`.
            if let Request::Key { keys, by, repeat } = &request {
                let parsed: Result<Vec<Keystroke>, _> = keys.split_whitespace().map(Keystroke::parse).collect();
                match parsed {
                    Ok(keystrokes) if *repeat => self.hold(keystrokes, sender(by), caller, reply, window, cx),
                    Ok(keystrokes) => self.press(keystrokes, sender(by), caller, reply, window, cx),
                    Err(err) => drop(reply.send(control::error(&err.to_string()))),
                }
                continue;
            }
            let origin = match &request {
                Request::Mouse { by, .. } | Request::Drag { by, .. } => sender(by),
                _ => Origin::Socket,
            };
            // `compose_drop` is a drop from the pointer: refused where a click is.
            let pointer = origin == Origin::Socket
                && matches!(
                    request,
                    Request::Mouse { .. }
                        | Request::Drag { .. }
                        | Request::MouseDown { .. }
                        | Request::MouseDrag { .. }
                        | Request::ComposeDrop { .. }
                );
            if pointer && self.model.sneak.is_some() {
                let _ = reply.send(control::error(sneak::ON));
                continue;
            }
            // Nor while the user types a name: a click ends it.
            if pointer && self.model.inline_input.is_some() {
                let _ = reply.send(control::error(ottospace_core::inline_input::INPUT_ON));
                continue;
            }
            // Nor under the quit question: a client's click outside the box would cancel it.
            if pointer && self.model.confirm.is_some() {
                let _ = reply.send(control::error(CONFIRM_UP));
                continue;
            }
            // So do pointer events, through the window's own handlers: a drag is GPUI's state.
            let events = match &request {
                Request::Mouse { action, button, x, y, clicks, modifiers, dx, dy, precise, .. } => {
                    let has = |m: control::Modifier| modifiers.contains(&m);
                    let mouse = Mouse {
                        kind: match action {
                            MouseAction::Wheel => {
                                MouseKind::Wheel { dx: f64::from(*dx), dy: f64::from(*dy), precise: *precise }
                            }
                            MouseAction::Exit => MouseKind::Exit,
                            MouseAction::Enter => MouseKind::Enter,
                            _ => MouseKind::Move,
                        },
                        x: f64::from(*x),
                        y: f64::from(*y),
                        clicks: (*clicks).min(3) as isize,
                        cmd: has(control::Modifier::Cmd),
                        ctrl: has(control::Modifier::Ctrl),
                        alt: has(control::Modifier::Alt),
                        shift: has(control::Modifier::Shift),
                    };
                    // The right button: a press or a release, never held for a drag. The middle one is
                    // held: a move between its press and release is its drag.
                    let event = match (button, action) {
                        (control::Button::Right, MouseAction::Down) => Mouse { kind: MouseKind::RightDown, ..mouse },
                        (control::Button::Right, MouseAction::Up) => Mouse { kind: MouseKind::RightUp, ..mouse },
                        (control::Button::Middle, MouseAction::Down) => {
                            self.middle_held = true;
                            Mouse { kind: MouseKind::MiddleDown, ..mouse }
                        }
                        (control::Button::Middle, MouseAction::Up) => {
                            self.middle_held = false;
                            Mouse { kind: MouseKind::MiddleUp, ..mouse }
                        }
                        (_, MouseAction::Move) if self.middle_held => Mouse { kind: MouseKind::MiddleDrag, ..mouse },
                        _ => self.pointer(*action, mouse),
                    };
                    self.abandoned = self.held.then(|| self.release_later(window, cx));
                    Some(vec![event])
                }
                Request::Drag { from, to, steps, .. } => {
                    // At most 256 moves: more adds nothing, and each draws a frame.
                    let steps = (*steps).clamp(1, 256);
                    let along = |i: usize| {
                        let t = i as f32 / steps as f32;
                        let (x, y) = (from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t);
                        let (cmd, ctrl, alt, shift) = (false, false, false, false);
                        Mouse { kind: MouseKind::Move, x: x.into(), y: y.into(), clicks: 1, cmd, ctrl, alt, shift }
                    };
                    let mut events = vec![self.pointer(MouseAction::Down, along(0))];
                    events.extend((1..=steps).map(|i| self.pointer(MouseAction::Move, along(i))));
                    events.push(self.pointer(MouseAction::Up, along(steps)));
                    Some(events)
                }
                _ => None,
            };
            if let Some(events) = events {
                self.inject(events, origin, caller, reply, window, cx);
                continue;
            }
            let mut failure: Option<String> = None;
            let action = match request {
                Request::State => None,
                Request::Quit => Some(Action::Quit),
                Request::OpenApp { name, window: id, axis } => {
                    // A task's agent's opens in its workspace; a dead pass opens nothing.
                    let opened = self.model.file_owner(caller, None);
                    let app = (name.as_str(), id.map_or(Which::Main, Which::Window));
                    failure = opened.and_then(|task| self.open_app(app, axis, false, task, window, cx)).err();
                    None
                }
                Request::Split { pane: Some(pane), .. } if self.model.pane(pane).is_none() => {
                    failure = Some(format!("no pane {pane}"));
                    None
                }
                Request::Split { axis, kind, pane } => {
                    let kind = match kind {
                        PaneKind::Terminal => Kind::Terminal,
                        PaneKind::Empty => Kind::Empty,
                    };
                    // A task's agent's opens in its workspace, never beside the user's pane in another;
                    // its `pane` must be there.
                    match self.model.file_owner(self.caller(pass.as_ref()), pane) {
                        Err(why) => {
                            failure = Some(why);
                            None
                        }
                        Ok(Some(owner)) => Some(Action::OpenOwned { kind, axis, beside: pane, cwd: None, owner }),
                        Ok(None) => Some(match pane {
                            Some(pane) => Action::SplitBeside { kind, axis, pane },
                            None => Action::Split { axis, kind },
                        }),
                    }
                }
                Request::Type { pane, text } => {
                    let id = pane.or(self.model.focused);
                    match id.and_then(|id| Some((id, self.terminals.get(&id)?))) {
                        Some((id, terminal)) => match self.model.pane_types(id, caller) {
                            Ok(()) => terminal.write(text.into_bytes()),
                            Err(why) => failure = Some(why),
                        },
                        None => failure = Some("no terminal pane to type into".into()),
                    }
                    None
                }
                Request::Close { pane } => {
                    let id = pane.or(self.model.focused).filter(|id| self.model.pane(*id).is_some());
                    failure = id.and_then(|id| self.model.pane_types(id, caller).err());
                    failure.is_none().then_some(Action::Close { pane })
                }
                Request::Focus { pane } => Some(Action::Focus { pane }),
                Request::FocusDir { dir } => Some(Action::FocusDir { dir }),
                Request::FocusCycle { delta } => Some(Action::FocusCycle { delta }),
                Request::Resize { dir } => Some(Action::Resize { dir }),
                Request::Swap { dir } => {
                    failure = self.model.key_access(caller).err();
                    failure.is_none().then_some(Action::SwapDir { dir })
                }
                Request::MovePane { pane: Some(pane), .. } if self.model.pane(pane).is_none() => {
                    failure = Some(format!("no pane {pane}"));
                    None
                }
                Request::MovePane { tab, .. } if tab >= self.model.bar_tabs() => {
                    failure = Some(format!("no tab at place {tab} on the tab bar"));
                    None
                }
                // Its own pane into its own tab: another's brought in would be its to read and type into.
                Request::MovePane { pane, tab } => {
                    let from =
                        pane.map_or_else(|| self.model.key_access(caller), |id| self.model.pane_access(id, caller));
                    failure = from.and_then(|()| self.model.tab_access(Some(tab), caller)).err();
                    failure.is_none().then_some(Action::MovePane { pane, tab })
                }
                Request::Equalize => Some(Action::Equalize),
                Request::DropPane { source, target, .. } if source == target => {
                    failure = Some("a pane cannot be dropped on itself".into());
                    None
                }
                Request::DropPane { source, target, .. }
                    if self.model.pane(source).is_none() || self.model.pane(target).is_none() =>
                {
                    failure = Some(format!("no pane {source} or no pane {target}"));
                    None
                }
                Request::DropPane { source, target, zone } => {
                    let access = |pane| self.model.pane_access(pane, caller);
                    failure = access(source).and_then(|()| access(target)).err();
                    failure.is_none().then_some(Action::DropPane { source, target, zone })
                }
                Request::Fit { pane } => {
                    failure = self.model.fit_refusal(pane);
                    failure.is_none().then_some(Action::Fit { pane })
                }
                Request::Enter { pane } => Some(Action::Enter { pane }),
                Request::Leave => Some(Action::Leave),
                // A test's toggle as the user's: it may open the sidebar overlay.
                Request::Section { section, by: Some(control::By::User) } => {
                    self.dispatch(Action::ToggleSection { section }, Origin::User, window, cx);
                    None
                }
                Request::Section { section, by: None } => Some(Action::ToggleSection { section }),
                // They would open over the labels: the core drops them, so say why.
                Request::Picker { .. } | Request::AxOverlay { .. } if self.model.sneak.is_some() => {
                    failure = Some(sneak::ON.into());
                    None
                }
                // These dispatch by themselves: the core's refusal would be a silent ok.
                Request::Picker { .. } | Request::AxOverlay { .. } | Request::Compose { .. }
                    if self.model.confirm.is_some() =>
                {
                    failure = Some(CONFIRM_UP.into());
                    None
                }
                // Nor while the user types a name.
                Request::Picker { .. } | Request::AxOverlay { .. } | Request::Compose { .. }
                    if self.model.inline_input.is_some() =>
                {
                    failure = Some(ottospace_core::inline_input::INPUT_ON.into());
                    None
                }
                Request::Picker { axis, new_tab } => {
                    self.open_picker(axis, new_tab, window, cx);
                    None
                }
                Request::NewTab => Some(Action::NewTab),
                Request::PaneTabNew => Some(Action::PaneTabNew),
                // Home has no tab on the bar: `select_space` 0 goes there.
                Request::SelectTab { index } if index >= self.model.bar_tabs() => {
                    failure = Some(format!("no tab at place {index} on the tab bar"));
                    None
                }
                Request::SelectTab { index } => Some(Action::SelectTab { index }),
                Request::CycleTab { delta } => Some(Action::CycleTab { delta }),
                Request::SelectSpace { index } => Some(Action::SpaceSelect { index }),
                Request::HideSpace { index } => Some(Action::SpaceHide { index }),
                Request::OpenSpace { space } => Some(Action::SpaceOpen { space }),
                Request::CloseTab { index } => {
                    failure = self.model.tab_closes(index, caller).err();
                    failure.is_none().then_some(Action::CloseTab { index })
                }
                Request::PickerQuery { query } => Some(Action::PickerQuery { query }),
                Request::PickerMove { delta } => Some(Action::PickerMove { delta }),
                Request::PickerChoose { .. } if self.model.picker.is_none() => {
                    failure = Some("the picker is not open".into());
                    None
                }
                Request::PickerChoose { index } => Some(Action::PickerChoose { index }),
                Request::PickerClose => Some(Action::ClosePicker),
                Request::Keys => Some(Action::ToggleKeys),
                Request::Key { .. } => None,                          // answered by `press`
                Request::Mouse { .. } | Request::Drag { .. } => None, // answered by `inject`
                // A press, a drag or the wheel may go to the program: as typing. A drag goes to the pane
                // its press was in, the user's too.
                Request::MouseDown { pane, .. } | Request::MouseDrag { pane, .. } | Request::Scroll { pane, .. }
                    if let Err(why) = (pane.or(self.model.focused).into_iter())
                        .chain(self.reporting.map(|(id, ..)| id))
                        .chain(self.dragging)
                        .try_for_each(|id| self.model.pane_types(id, caller)) =>
                {
                    failure = Some(why);
                    None
                }
                Request::MouseDown { pane, x, y, clicks } => {
                    match self.cell_position(pane, x, y) {
                        Ok((id, position)) => {
                            let modifiers = Modifiers::default();
                            let (button, first_mouse) = (MouseButton::Left, false);
                            let event =
                                MouseDownEvent { button, position, modifiers, click_count: clicks, first_mouse };
                            // In the order GPUI calls them: the root's capture, the terminal's
                            // handler, then the pane's.
                            if self.model.visual.is_some() {
                                self.dispatch(Action::LeaveVisual, Origin::Socket, window, cx);
                            }
                            self.terminal_mouse_down(id, &event, window, cx);
                            self.click_pane(id, &event, window, cx);
                        }
                        Err(err) => failure = Some(err),
                    }
                    None
                }
                Request::MouseDrag { pane, x, y } => {
                    match self.cell_position(pane, x, y) {
                        Ok((_, position)) => {
                            let pressed_button = Some(MouseButton::Left);
                            let event = MouseMoveEvent { position, pressed_button, modifiers: Modifiers::default() };
                            let shown = self.state_panes();
                            self.mouse_move(&event, &shown, cx);
                        }
                        Err(err) => failure = Some(err),
                    }
                    None
                }
                Request::Scroll { pane, lines } => {
                    match pane.or(self.model.focused).filter(|id| self.terminals.contains_key(id)) {
                        Some(id) => self.wheel(id, ScrollDelta::Lines(point(0., lines)), None, cx),
                        None => failure = Some("no terminal pane to scroll".into()),
                    }
                    None
                }
                // A test's drop on a pane: the user's, as a drag from Finder is.
                Request::ComposeDrop { paths, pane: Some(pane) }
                    if matches!(self.model.pane(pane).map(|p| &p.kind), Some(Kind::Explorer { .. })) =>
                {
                    self.dispatch(
                        Action::ExplorerDrop { pane, dir: String::new(), from: paths },
                        Origin::User,
                        window,
                        cx,
                    );
                    None
                }
                Request::ComposeDrop { paths, pane: Some(pane) }
                    if matches!(self.model.pane(pane).map(|p| &p.kind), Some(Kind::Web { .. })) =>
                {
                    let paths: Vec<std::path::PathBuf> = paths.iter().map(Into::into).collect();
                    self.web.drop_files(pane, None, &paths);
                    None
                }
                Request::ComposeDrop { paths, pane: Some(pane) } => {
                    let action = Action::PaneDrop { pane, paths, unreadable: 0 };
                    self.dispatch(action, Origin::User, window, cx);
                    None
                }
                Request::ComposeDrop { .. } if self.model.compose.is_none() => {
                    failure = Some("the new-task box is not open".into());
                    None
                }
                Request::ComposeDrop { paths, pane: None } => {
                    let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
                    self.compose_attach(&paths, Origin::Socket, window, cx);
                    None
                }
                // The box holds captures: this text has no box to go to.
                Request::Compose { .. } if self.model.capture.is_some() => {
                    failure = Some(ottospace_core::capture_model::DRAFT_OPEN.into());
                    None
                }
                Request::Compose { text } => {
                    self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
                    self.tell_compose_context(cx);
                    let was_open = self.model.compose.is_some();
                    self.dispatch(Action::OpenCompose { text }, Origin::Socket, window, cx);
                    // A draft that did not reach the user must not look delivered.
                    if was_open || self.model.compose.is_none() {
                        failure = Some("the box did not open: it is open already, or the picker, the key reference, visual mode or sneak mode is in the way".into());
                    }
                    None
                }
                Request::TaskNew { line, open, body, machine } => {
                    if let Err(why) = workers::query::fits(&line, body.as_deref()) {
                        let _ = reply.send(control::error(&why));
                        continue;
                    }
                    // An agent's pass marks the task its agent's words; a dead one files nothing.
                    let by = match self.caller(pass.as_ref()) {
                        Caller::Anyone => None,
                        Caller::Task(id) => Some(id),
                        Caller::Unknown => {
                            let _ = reply.send(control::error("this pass is no running agent's: no task filed"));
                            continue;
                        }
                    };
                    self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
                    self.file_when_read(Filing::Line { open, body, by, suggest: machine }, line, reply);
                    continue;
                }
                Request::TaskEvidence { id, path, kind, summary, subject, role, text } => {
                    let ask = evidence::Ask { id, path, kind, summary, subject, role, text };
                    self.serve_evidence(ask, pass.as_ref(), reply, window, cx);
                    continue;
                }
                Request::TaskAdd { title, .. } if title.chars().count() > MAX_TITLE => {
                    failure = Some(format!("the title is longer than {MAX_TITLE} characters"));
                    None
                }
                // A tab that is gone, or that another task has, cannot become this task's: say so,
                // or the caller believes its work is filed under the task.
                Request::TaskAdd { tab: Some(tab), .. } if self.model.tabs.iter().all(|t| t.id != tab) => {
                    failure = Some(format!("no tab with id {tab}"));
                    None
                }
                Request::TaskAdd { tab: Some(tab), .. }
                    if self.model.tabs.iter().any(|t| t.id == tab && t.space.task().is_some()) =>
                {
                    failure =
                        Some(format!("tab {tab} belongs to another task; leave out `tab` to file a task without one"));
                    None
                }
                Request::TaskAdd { title, priority, state, tab, agent, paths, skills } => {
                    // `claude@high`: the agent and its effort.
                    let split = agent.as_deref().map(ottospace_core::agents::split);
                    let (agent, effort) =
                        split.map(|(name, level)| (name.to_string(), level.map(String::from))).unzip();
                    let assign = Assign { agent, effort: effort.flatten(), paths, skills, resolved: Vec::new() };
                    if assign.agent.is_none() && assign.skills.is_empty() {
                        // No name to check: nothing to read.
                        self.dispatch(
                            Action::TaskAdd { title, priority, state, tab, assign },
                            Origin::Socket,
                            window,
                            cx,
                        );
                        let task = serde_json::json!(self.model.tasks.list.last());
                        let _ = reply.send(serde_json::json!({ "ok": true, "task": task }).to_string());
                    } else {
                        self.file_when_read(Filing::Task { title, priority, state, tab, assign }, String::new(), reply);
                    }
                    continue;
                }
                Request::TaskUndo => Some(Action::TaskUndo),
                Request::TaskGroup { heading } => Some(Action::ToggleGroup { heading }),
                Request::SessionAdopt { runner, id } => Some(Action::SessionAdopt { runner, id }),
                Request::SessionHide { runner, id } => Some(Action::SessionHide { runner, id }),
                Request::SessionClick { runner, id } => Some(Action::SessionClick { runner, id }),
                Request::SessionsRange { range } => Some(Action::SessionsRange { range }),
                Request::TaskSetState { id, .. }
                | Request::TaskSnooze { id, .. }
                | Request::TaskHold { id }
                | Request::TaskDismiss { id }
                | Request::TaskRename { id, .. }
                    if self.model.tasks.get(id).is_none() =>
                {
                    failure = Some(format!("no task {id}"));
                    None
                }
                Request::TaskSetState { id, state } => Some(Action::TaskSetState { id, state }),
                Request::TaskSnooze { id, seconds } => {
                    Some(Action::TaskSnooze { id, until: now_ms().saturating_add(seconds.saturating_mul(1000)) })
                }
                Request::TaskHold { id } => Some(Action::TaskHold { id }),
                Request::TaskDismiss { id } => Some(Action::TaskDismiss { id }),
                // Any task's agent may rename any task (the user's spoken ask names another); a dead pass none.
                Request::TaskRename { id, name } => match self.caller(pass.as_ref()) {
                    Caller::Unknown => {
                        failure = Some("this pass is no running agent's: no task renamed".into());
                        None
                    }
                    Caller::Anyone | Caller::Task(_) => Some(Action::TaskName { id, name }),
                },
                Request::TaskList => {
                    self.dispatch(Action::Tick { now: now_ms() }, Origin::Socket, window, cx);
                    let _ = reply.send(serde_json::json!({ "ok": true, "inbox": self.inbox() }).to_string());
                    continue;
                }
                Request::Machines => {
                    let message = match self.model.machines_listed(now_ms(), &self.status_usage) {
                        Ok(machines) => serde_json::json!({ "ok": true, "machines": machines }).to_string(),
                        Err(why) => control::error(why),
                    };
                    let _ = reply.send(message);
                    continue;
                }
                Request::TaskPop => {
                    self.dispatch(Action::Tick { now: now_ms() }, Origin::Socket, window, cx);
                    let next = self.model.next_task();
                    let task = serde_json::json!(next.and_then(|id| self.model.tasks.get(id)));
                    self.dispatch(Action::TaskGo { id: None }, Origin::Socket, window, cx);
                    // False: it has no tab, or the picker or the key reference is in the way.
                    let opened = next.is_some() && self.model.tab_task() == next;
                    let _ = reply.send(serde_json::json!({ "ok": true, "task": task, "opened": opened }).to_string());
                    continue;
                }
                Request::TaskOpen { id } if self.model.tasks.get(id).is_none() => {
                    failure = Some(format!("no task {id}"));
                    None
                }
                Request::TaskOpen { id } => Some(Action::TaskGo { id: Some(id) }),
                Request::Repos => Some(Action::SetRepos { repos: repos::scan() }),
                Request::OpenRepo { path, .. } if !self.model.repo_listed(&path) => {
                    failure = Some("no listed repository at that path".into());
                    None
                }
                // Deleted or moved since the list was read: do not open a shell somewhere else.
                Request::OpenRepo { path, .. } if !std::path::Path::new(&path).is_dir() => {
                    failure = Some(format!("{path} is not a directory any more"));
                    None
                }
                // A task's agent's terminal opens in its workspace, as `split`'s.
                Request::OpenRepo { path, axis } => match self.model.file_owner(self.caller(pass.as_ref()), None) {
                    Err(why) => {
                        failure = Some(why);
                        None
                    }
                    Ok(Some(owner)) => {
                        Some(Action::OpenOwned { kind: Kind::Terminal, axis, beside: None, cwd: Some(path), owner })
                    }
                    Ok(None) => Some(Action::OpenRepo { path, axis }),
                },
                // Judged before the core: one line, absolute, and on disk a regular file (the
                // viewer reads it again itself, and shows what it finds).
                Request::OpenFile { beside: Some(pane), .. } if self.model.pane(pane).is_none() => {
                    failure = Some(format!("no pane {pane}"));
                    None
                }
                Request::OpenFile { line: None, last: Some(_), .. } => {
                    failure = Some("open_file: `last` needs a `line`".into());
                    None
                }
                Request::OpenFile { line: Some(0), .. } | Request::OpenFile { last: Some(0), .. } => {
                    failure = Some("open_file: lines count from 1".into());
                    None
                }
                Request::OpenFile { path, beside, line, last, tab } => {
                    // A task's agent's opens in its workspace (`owner_place`), beside its own panes alone.
                    match viewer::open_refusal(&path)
                        .map_or_else(|| self.model.file_owner(self.caller(pass.as_ref()), beside), Err)
                    {
                        Err(why) => {
                            failure = Some(why);
                            None
                        }
                        // HTML in a web pane on its `file:///` address, while Chromium runs, a
                        // file it reads (plain, no symlink, at most `MAX_PAGE`) and a path an address
                        // takes (`/a\b.html`: none); else its source.
                        Ok(owner) if line.is_none() && self.draws_as_page(&path) => {
                            Some(Action::OpenPage { path, beside, owner, tab })
                        }
                        Ok(owner) => {
                            let at =
                                line.and_then(|line| ottospace_core::viewer::Lines::new(line, last.unwrap_or(line)));
                            Some(Action::OpenFile { path, axis: Axis::Right, beside, reuse: false, at, owner, tab })
                        }
                    }
                }
                // A test run only (refused above otherwise): the folder the user's picker would give.
                Request::RepoAdd { path } => {
                    // All of it the user's, what it says too.
                    self.with_origin(Origin::User, |this| this.add_repo(Path::new(&path), Origin::User, window, cx));
                    None
                }
                // A test run only (refused above otherwise): the user's capture key, pressed by the test.
                Request::CaptureStart { pane } => {
                    failure =
                        self.with_origin(Origin::User, |this| this.capture_pane(pane, Origin::User, window, cx)).err();
                    None
                }
                // A test run only (refused above otherwise): the user's bug key, pressed by the test.
                Request::BugStart => {
                    failure = self.with_origin(Origin::User, |this| this.bug_start(Origin::User, window, cx)).err();
                    None
                }
                // A test run only: a terminal's folder's city under it, its background see-through.
                Request::CityUnder { pane, opacity } => {
                    self.city_under = pane.map(|pane| (pane, opacity.clamp(0., 1.)));
                    cx.notify();
                    None
                }
                // A test run only: the Developer command's spin, as the user's.
                Request::CitySpin => {
                    self.with_origin(Origin::User, |this| this.city_spin_start(Origin::User, window, cx));
                    None
                }
                // A test run only: Ask's words or ↵, as the user's.
                Request::AskBar { text, confirm } => {
                    self.with_origin(Origin::User, |this| {
                        if let Some(text) = text {
                            this.dispatch(Action::AskBarOpen, Origin::User, window, cx);
                            this.dispatch(Action::AskBarSubmit { text }, Origin::User, window, cx);
                        }
                        if confirm {
                            this.dispatch(Action::AskBarConfirm, Origin::User, window, cx);
                        }
                    });
                    None
                }
                // A test run only: macOS's answer to the ask, as the system's.
                Request::AuthAnswer { ok } => {
                    let since = self.model.curtain.map_or(0, |c| c.since);
                    self.curtain_answered(since, ok, window, cx);
                    None
                }
                // A test run only: another app came to the front, as the shell would see it.
                Request::AppActivated => {
                    self.curtain_front_lost(window, cx);
                    None
                }
                // A test run only: the pointer near the side rail, or its drop.
                Request::SideRail { at, now, drop } => {
                    use ottospace_core::model::side_rail::Act;
                    if let Some([x, y]) = at {
                        self.dispatch(
                            Action::SideRail(Act::Pointer { x, y, now, held: false }),
                            Origin::System,
                            window,
                            cx,
                        );
                    }
                    if let Some(at) = drop {
                        self.side_rail_dropped(at, window, cx);
                    }
                    None
                }
                // A test run only: back from a hide, nothing activated.
                Request::Unhide => {
                    ottospace_mac::window::unhide_without_activation();
                    None
                }
                // A test run only: the Developer command's timed typing, as the user's.
                Request::TypingTime { full, busy } => {
                    self.with_origin(Origin::User, |this| this.typing_start(Origin::User, (full, busy), window, cx));
                    None
                }
                Request::InspectorFixture { pane, app, tree } => match pane.or(self.model.focused) {
                    Some(pane) => {
                        self.dispatch(Action::InspectorOpen { pane, app }, Origin::User, window, cx);
                        // As the shell's own read would land.
                        let frame = ottospace_core::ax::Frame { x: 0., y: 0., w: 4000., h: 4000. };
                        let read = Action::InspectorRead { pane, tree, window: frame, millis: 0. };
                        self.dispatch(read, Origin::System, window, cx);
                        None
                    }
                    None => {
                        failure = Some("no pane".into());
                        None
                    }
                },
                Request::CityFocus { pane, path, trail } => {
                    let caller = self.caller(pass.as_ref());
                    let result = self.city_visit(pane, caller, &path, &trail, window, cx);
                    let _ = reply.send(match result {
                        Ok(()) => r#"{"ok":true}"#.into(),
                        Err(why) => control::error(why),
                    });
                    continue;
                }
                Request::Windows => {
                    let caller = self.caller(pass.as_ref());
                    let _ = reply.send(self.windows_reply(caller));
                    continue;
                }
                Request::Displays => {
                    let _ = reply.send(self.displays_reply(window, cx));
                    continue;
                }
                Request::WindowRead { window: id, depth, nodes, query } => {
                    let pick = Pick { root: None, query };
                    self.serve_window_read(id, pass, ((depth, nodes), pick), reply, window, cx);
                    continue;
                }
                Request::WindowLook { window: id } => {
                    self.serve_window_look(id, pass, reply, window, cx);
                    continue;
                }
                Request::WindowPress { window: id, node, status } => {
                    self.serve_window_act(id, node, None, status, pass, reply, window, cx);
                    continue;
                }
                Request::WindowSet { window: id, node, value, status } => {
                    self.serve_window_act(id, node, Some(value), status, pass, reply, window, cx);
                    continue;
                }
                Request::WindowPlace { window: id, display, region, rect } => {
                    let action = match control::region(region, rect) {
                        Ok(Some(region)) => Ok(Action::WindowPlace { window: id, display, region }),
                        Ok(None) => Err("give a region or a rect"),
                        Err(why) => Err(why),
                    };
                    let _ = reply.send(self.serve_desktop_act(action, pass.as_ref(), window, cx));
                    continue;
                }
                Request::WindowTile { windows, display } => {
                    let action = Ok(Action::WindowTile { windows, display });
                    let _ = reply.send(self.serve_desktop_act(action, pass.as_ref(), window, cx));
                    continue;
                }
                Request::LayoutUndo => {
                    let _ = reply.send(self.serve_desktop_act(Ok(Action::LayoutUndo), pass.as_ref(), window, cx));
                    continue;
                }
                Request::AppOpen { app, region, rect } => {
                    let action = control::region(region, rect).map(|region| Action::AppOpen { app, region });
                    let _ = reply.send(self.serve_desktop_act(action, pass.as_ref(), window, cx));
                    continue;
                }
                Request::DesktopFixture { windows } => {
                    self.dispatch(Action::DesktopWindows { windows }, Origin::System, window, cx);
                    None
                }
                Request::Workspace { pane } => {
                    let caller = self.caller(pass.as_ref());
                    let message = match self.model.workspace_view(caller, pane).map(serde_json::to_value) {
                        Ok(Ok(mut view)) => {
                            view["ok"] = true.into();
                            self.mark_crashed(&mut view);
                            view.to_string()
                        }
                        Ok(Err(err)) => control::error(&err.to_string()),
                        Err(why) => control::error(&why),
                    };
                    let _ = reply.send(message);
                    continue;
                }
                Request::PaneFocus { panes } => {
                    let Caller::Task(id) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error("pane_focus requires a live task pass"));
                        continue;
                    };
                    match self.model.pane_question(id, panes) {
                        Ok(question) => self.task_decision(id, question, reply, client, window, cx),
                        Err(why) => drop(reply.send(control::error(why))),
                    }
                    continue;
                }
                Request::TaskDecision { question, why, recommend, options, critical, proof } => {
                    let Caller::Task(id) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error("task_decision requires a live task pass"));
                        continue;
                    };
                    let question = ottospace_core::ask::task_question(&question, &why, &recommend, options, critical)
                        .map_err(str::to_string)
                        .and_then(|question| self.model.proof_question(id, question, proof));
                    match question {
                        Ok(question) => self.task_decision(id, question, reply, client, window, cx),
                        Err(why) => drop(reply.send(control::error(&why))),
                    }
                    continue;
                }
                Request::TaskHandoff { summary, decisions, open, verify, files } => {
                    let Caller::Task(id) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error("task_handoff requires a live task pass"));
                        continue;
                    };
                    let given = ottospace_core::handoff::Given { summary, decisions, open, verify, files };
                    let given = match given.checked() {
                        Ok(given) => given,
                        Err(why) => {
                            let _ = reply.send(control::error(&why));
                            continue;
                        }
                    };
                    let at = now_ms();
                    self.dispatch(Action::TaskHandoff { id, given: Box::new(given), at }, Origin::Socket, window, cx);
                    let saved = self.model.tasks.get(id).and_then(|task| task.handoff.as_ref()).filter(|h| h.at == at);
                    let _ = reply.send(match saved {
                        Some(h) => serde_json::json!({ "ok": true, "handoff": h.seen() }).to_string(),
                        None => control::error(&format!("task {id}: no handoff saved")),
                    });
                    continue;
                }
                Request::TaskLinkPr { pr } => {
                    let Caller::Task(id) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error("task_link_pr requires a live task pass"));
                        continue;
                    };
                    let Some(link) = Link::parse(&pr) else {
                        let _ = reply.send(control::error(crate::factories::BAD_PR));
                        continue;
                    };
                    let links = vec![Link { own: true, ..link }];
                    self.dispatch(Action::TaskPrs { id, links, read: false }, Origin::Socket, window, cx);
                    let own = self.model.tasks.get(id).map(|task| task.prs.iter().filter(|link| link.own));
                    let own: Vec<&Link> = own.into_iter().flatten().collect();
                    let _ = reply.send(serde_json::json!({ "ok": true, "task": id, "prs": own }).to_string());
                    continue;
                }
                Request::FactoryResult { done, summary, pr, output, packets, decision, findings } => {
                    let Caller::Task(id) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error("factory_result requires a live task pass"));
                        continue;
                    };
                    let said =
                        self.factory_result(id, (done, summary, pr, output, packets), (decision, findings), window, cx);
                    let _ = reply.send(said.map_or_else(|why| control::error(&why), |said| said.to_string()));
                    continue;
                }
                Request::AgentMemory { note, key, scope } => {
                    let Caller::Task(id) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error("agent_memory requires a live task pass"));
                        continue;
                    };
                    // Checked, then applied to the file as it reads now: the reply says if it landed.
                    let save = ottospace_core::memory::Scope::read(scope.as_deref())
                        .and_then(|scope| self.model.memory_op(id, scope, key.as_deref(), note.as_deref()))
                        .map_err(String::from)
                        .and_then(|save| self.memory_save(id, save, window, cx));
                    let _ = reply.send(save.unwrap_or_else(|why| control::error(&why)));
                    continue;
                }
                Request::CommentReply { comment, text } => {
                    let Caller::Task(task) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error("comment_reply requires a live task pass"));
                        continue;
                    };
                    let why = self.model.comment_unanswerable(task, comment, &text);
                    if why.is_none() {
                        self.dispatch(Action::CommentReply { task, comment, text }, Origin::Socket, window, cx);
                    }
                    let _ = reply.send(why.map_or(serde_json::json!({ "ok": true }).to_string(), control::error));
                    continue;
                }
                Request::ReviewTour { checkout, stops } => {
                    let Caller::Task(task) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error("review_tour requires a live task pass"));
                        continue;
                    };
                    let why = self.model.tour_refused(task, &checkout, &stops);
                    if why.is_none() {
                        self.dispatch(Action::TourOffered { task, checkout, stops }, Origin::Socket, window, cx);
                    }
                    let ok = serde_json::json!({ "ok": true }).to_string();
                    let _ = reply.send(why.map_or(ok, |why| control::error(&why)));
                    continue;
                }
                Request::Handoff { id } => {
                    let message = match self.model.handoff_task(id, self.caller(pass.as_ref())) {
                        Err(why) => control::error(why),
                        Ok(id) => match self.model.tasks.get(id) {
                            None => control::error(&format!("no task {id}")),
                            Some(task) => {
                                let handoff = task.handoff.as_ref().map(|h| {
                                    let mut read = serde_json::json!(h);
                                    read["untrusted"] = true.into();
                                    read["warning"] = ottospace_core::handoff::WARNING.into();
                                    read
                                });
                                serde_json::json!({ "ok": true, "task": id, "handoff": handoff }).to_string()
                            }
                        },
                    };
                    let _ = reply.send(message);
                    continue;
                }
                Request::SessionSearch { query, limit } => {
                    let Caller::Task(id) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error("session_search requires a live task pass"));
                        continue;
                    };
                    let task = self.model.tasks.get(id);
                    let (Some(dir), Some(dirs)) = (task.and_then(|t| t.dir()).cloned(), config::session_dirs()) else {
                        let _ = reply.send(control::error("no repository or no session reading: nothing to search"));
                        continue;
                    };
                    let skip = self.model.sessions_unsearched(id).into_iter();
                    let skip: Vec<_> = skip
                        .filter_map(|(runner, id)| Some((ottospace_core::runner::RunnerId::named(&runner)?, id)))
                        .collect();
                    let apart = self.model.folders_unsearched(id);
                    // One at a time, off the UI thread: a search may read hundreds of megabytes.
                    static SEARCHING: AtomicBool = AtomicBool::new(false);
                    if SEARCHING.swap(true, Relaxed) {
                        let _ = reply.send(control::error("session_search: another search is running; ask again"));
                        continue;
                    }
                    std::thread::spawn(move || {
                        let _ = reply.send(session_search(&dir, &dirs, &query, limit, &skip, &apart));
                        SEARCHING.store(false, Relaxed);
                    });
                    continue;
                }
                Request::RoutineNote { routine, text, why } => {
                    let _ = reply.send(self.serve_routine_note(routine, text, why, pass.as_ref(), window, cx));
                    continue;
                }
                Request::RoutineNoteDone { note, did } => {
                    let _ = reply.send(self.serve_routine_note_done(note, did, pass.as_ref(), window, cx));
                    continue;
                }
                Request::SessionSend { to, text, why } => {
                    let Caller::Task(from) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error("session_send requires a live task pass"));
                        continue;
                    };
                    use ottospace_core::talk::Subject;
                    let to = match to {
                        control::SendTo::Task(to) => Subject::Task(to.task),
                        control::SendTo::Session(to) => Subject::Session { runner: to.runner, id: to.session },
                    };
                    let given = ottospace_core::drafts::Given { to: self.model.draft_target(from, to), text, why };
                    let Subject::Session { runner, id } = given.to.clone() else {
                        let _ = reply.send(self.session_send(from, given, None, window, cx));
                        continue;
                    };
                    let config = config::session_dirs();
                    // One at a time, off the UI thread: it looks through every folder of sessions.
                    static LOOKING: AtomicBool = AtomicBool::new(false);
                    if LOOKING.swap(true, Relaxed) {
                        let _ = reply.send(control::error("session_send: another is being looked up; ask again"));
                        continue;
                    }
                    let look = cx.background_executor().spawn(async move {
                        let found = config.and_then(|config| session_titled(&config, &runner, &id));
                        LOOKING.store(false, Relaxed);
                        found
                    });
                    cx.spawn_in(window, async move |this, cx| {
                        let found = look.await;
                        let _ = this.update_in(cx, |this, window, cx| {
                            // Its pass may have ended meanwhile, or a task taken the session.
                            let message = match this.caller(pass.as_ref()) {
                                Caller::Task(now) if now == from => {
                                    let given = ottospace_core::drafts::Given {
                                        to: this.model.draft_target(from, given.to),
                                        ..given
                                    };
                                    if found.is_none() && given.to.task().is_none() {
                                        control::error("to: no such session (session_search lists your repository's)")
                                    } else {
                                        this.session_send(from, given, found.flatten(), window, cx)
                                    }
                                }
                                _ => control::error("session_send requires a live task pass"),
                            };
                            let _ = reply.send(message);
                        });
                    })
                    .detach();
                    continue;
                }
                Request::SessionDrafts => {
                    let message = match self.caller(pass.as_ref()) {
                        Caller::Task(from) => {
                            let drafts = self.model.tasks.get(from).map(|t| t.drafts.as_slice()).unwrap_or_default();
                            let drafts = ottospace_core::drafts::listed(drafts);
                            serde_json::json!({ "ok": true, "drafts": drafts }).to_string()
                        }
                        _ => control::error("session_drafts requires a live task pass"),
                    };
                    let _ = reply.send(message);
                    continue;
                }
                Request::TaskBrief { id, tab } => {
                    let caller = self.caller(pass.as_ref());
                    let _ = reply.send(self.serve_brief(id, caller, tab));
                    continue;
                }
                Request::Capture { pane, history } => {
                    let id = pane.or(self.model.focused);
                    // A task's agent reads only its own workspace's terminals.
                    if let Some(Err(why)) = id.map(|id| self.model.pane_reads(id, self.caller(pass.as_ref()))) {
                        let _ = reply.send(control::error(&why));
                        continue;
                    }
                    let message = match id.and_then(|id| self.terminals.get(&id).map(|t| (id, t))) {
                        Some((id, t)) => {
                            serde_json::json!({ "ok": true, "pane": id, "text": t.text(history) }).to_string()
                        }
                        None => control::error("no terminal pane to capture"),
                    };
                    let _ = reply.send(message);
                    continue;
                }
                // A test run only: the input method's words, as macOS hands them to the field's handler.
                Request::InputMethod { mark, selected, commit } => {
                    use ottospace_core::edit::Edit;
                    // An editor with the keyboard takes them (`editing.rs`), as the user's.
                    if self.viewer_ime().is_some() {
                        let input = std::mem::replace(&mut self.input, Origin::User);
                        match mark.as_ref().or(commit.as_ref()) {
                            Some(text) => self.viewer_ime_input(None, text, mark.is_some(), window, cx),
                            None => self.viewer_unmark(window, cx),
                        };
                        self.input = input;
                        let _ = reply.send(serde_json::json!({ "ok": true, "candidate": null }).to_string());
                        continue;
                    }
                    if self.model.field().is_none() {
                        let _ = reply.send(control::error("no field has the keyboard"));
                        continue;
                    }
                    // As the field's input handler takes them (`field.rs`), the user's.
                    let edit = match (mark, commit) {
                        (Some(text), _) => Edit::Mark { range: None, text, selected: selected.map(|[a, b]| a..b) },
                        (None, Some(text)) => Edit::Replace { range: None, text },
                        (None, None) => Edit::Unmark,
                    };
                    self.dispatch(Action::FieldEdit { edit }, Origin::User, window, cx);
                    // Where the candidate window goes: the page's caret as last drawn, else under what is marked.
                    let at = self.model.field().map(|(_, field)| {
                        let range = field.marked().unwrap_or_else(|| field.selection());
                        field.utf16(range.start)..field.utf16(range.end)
                    });
                    let candidate = at.and_then(|at| self.candidate(at, None)).map(rect);
                    let _ = reply.send(serde_json::json!({ "ok": true, "candidate": candidate }).to_string());
                    continue;
                }
                Request::EditWait { pane, path } => {
                    self.edit_wait(pane, path, reply, client, window, cx);
                    continue;
                }
                Request::Wait { pane, pattern, timeout_ms } => {
                    self.wait(pane, &pattern, timeout_ms, pass, reply, cx);
                    continue;
                }
                // Only to the task the user let see the pane (agent mode): its pass says who asks.
                Request::AppRead { pane, depth, nodes, root, query } => {
                    self.serve_app(
                        pane,
                        AppUse::Read,
                        pass,
                        (depth, nodes),
                        Pick { root, query },
                        reply,
                        None,
                        window,
                        cx,
                    );
                    continue;
                }
                Request::AxTree { pane, depth, nodes } => {
                    // The canary's seam is a test run's alone: outside one, `ax_tree` is gated.
                    let canary = self.host_only.filter(|_| std::env::var_os("OTTOSPACE_E2E").is_some());
                    let Some(pane) = pane.or(self.model.focused) else {
                        let _ = reply.send(control::error("not an app pane"));
                        continue;
                    };
                    // An app-window test run hosts the canary alone, and has no user to grant
                    // a level: its tree is read as before (`OTTOSPACE_HOST_ONLY`, `e2e_apps.rs`).
                    match canary {
                        Some(_) => self.serve_canary_tree(pane, (depth, nodes), reply, cx),
                        None => self.serve_app(
                            pane,
                            AppUse::Read,
                            pass,
                            (depth, nodes),
                            Pick::default(),
                            reply,
                            None,
                            window,
                            cx,
                        ),
                    }
                    continue;
                }
                Request::PaneRecordStart { pane, max_s } => {
                    let _ = reply.send(self.serve_record_start(pane, max_s, pass, window, cx));
                    continue;
                }
                Request::PaneRecordStop { pane } => {
                    self.serve_record_stop(pane, pass, reply, window, cx);
                    continue;
                }
                Request::PaneSnapshot { pane } => {
                    self.serve_pane_snapshot(pane, pass, reply, window, cx);
                    continue;
                }
                Request::AppLook { pane } => {
                    self.serve_app(pane, AppUse::Look, pass, (None, None), Pick::default(), reply, None, window, cx);
                    continue;
                }
                // At See and act, a task acts on an app pane (agent mode): its pass says who asks.
                Request::AppPress { pane, node, status } => {
                    self.serve_app_act(pane, node, None, status, pass, reply, window, cx);
                    continue;
                }
                Request::AppSet { pane, node, value, status } => {
                    self.serve_app_act(pane, node, Some(value), status, pass, reply, window, cx);
                    continue;
                }
                Request::TerminalOpen => {
                    let answer = self.terminal_open(caller, window, cx);
                    let _ = reply.send(answer.unwrap_or_else(|why| control::error(&why)));
                    continue;
                }
                Request::TerminalType { pane, text } => {
                    let answer = self.terminal_type(pane, &text, caller);
                    let _ = reply.send(answer.unwrap_or_else(|why| control::error(&why)));
                    continue;
                }
                // At See and act, the page's task acts on it (agent mode): its pass says who asks.
                Request::WebClick { pane, node, button, status } => {
                    self.serve_web_act(pane, agent_mode::WebAct::Click(node, button), status, pass, reply, window, cx);
                    continue;
                }
                Request::WebType { pane, node, text, replace, status } => {
                    self.serve_web_act(
                        pane,
                        agent_mode::WebAct::Type { node, text, replace, shown: false },
                        status,
                        pass,
                        reply,
                        window,
                        cx,
                    );
                    continue;
                }
                Request::WebSteps { pane, steps, timeout_ms, status } => {
                    self.serve_web_steps(pane, steps, timeout_ms, status, pass, reply, window, cx);
                    continue;
                }
                Request::WebKey { pane, key, status } => {
                    self.serve_web_act(pane, agent_mode::WebAct::Key(key), status, pass, reply, window, cx);
                    continue;
                }
                Request::WebScroll { pane, dy, status } => {
                    self.serve_web_act(pane, agent_mode::WebAct::Scroll(dy), status, pass, reply, window, cx);
                    continue;
                }
                Request::WebGo { pane, url, status } => {
                    self.serve_web_act(pane, agent_mode::WebAct::Go(url), status, pass, reply, window, cx);
                    continue;
                }
                Request::WebConsole { pane } => {
                    self.serve_web_console(pane, pass, reply, window, cx);
                    continue;
                }
                Request::WebNetwork { pane, pattern, limit } => {
                    self.serve_web_network(pane, (pattern, limit), pass, reply, window, cx);
                    continue;
                }
                Request::WebEval { pane, expression } => {
                    self.serve_web_eval(pane, expression, pass, reply, window, cx);
                    continue;
                }
                Request::WebOpen { url, profile } => {
                    self.serve_web_open(url, profile, pass, reply, window, cx);
                    continue;
                }
                Request::WebWait { pane, root, query, gone, quiet, quiet_ms, requests, timeout_ms } => {
                    if quiet && (root.is_some() || query.is_some() || gone) {
                        let _ = reply
                            .send(control::error("`quiet` waits on requests, not a node: drop root, query and gone"));
                        continue;
                    }
                    let until = match quiet {
                        true => agent_mode::Until::Quiet { quiet_ms, requests },
                        false => agent_mode::Until::Node { pick: Pick { root, query }, gone },
                    };
                    self.serve_web_wait(pane, until, timeout_ms, pass, reply, window, cx);
                    continue;
                }
                Request::AxOverlay { refresh } => {
                    failure = self.toggle_ax_overlay(refresh, window, cx).err();
                    None
                }
                Request::Sneak => {
                    self.serve_sneak(reply, caller, window, cx);
                    continue;
                }
                Request::SneakAppTree { window: frame, crop, content, tree } => {
                    let read = ottospace_core::sneak_apps::AppRead { window: frame, crop, content, root: tree };
                    failure = self.serve_sneak_app_tree(read, window, cx).err();
                    None
                }
                Request::CommentFixture { windows } => {
                    // A made-up Electron window's made-up mode: never a write to a real process.
                    if windows.iter().any(|w| w.filled.is_some()) {
                        self.ax_mode_fake(comment::FIXTURE_PID);
                    }
                    self.comments.fixture = Some(windows);
                    None
                }
                Request::CommentInput { input } => {
                    self.comment_input(input, window, cx);
                    None
                }
                Request::Calendar { day, days } => {
                    let _ = reply.send(self.calendar_reply(day.as_deref(), days));
                    continue;
                }
                Request::Projects => {
                    self.projects.told.push(reply);
                    continue;
                }
                Request::Todos { suggest, why } => {
                    let _ = reply.send(self.serve_todos(suggest, why, pass.as_ref(), window, cx));
                    continue;
                }
                Request::TaskMove { machine, why } => {
                    let Caller::Task(task) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error(
                            "task_move requires a live task pass: the user answers it in that task's conversation",
                        ));
                        continue;
                    };
                    let now = now_ms();
                    let asked = self.model.move_proposable(task, &machine, &why, now);
                    // Refused too: it counts in the hour's.
                    drop(self.dispatch(Action::MovePropose { task, machine, why, now }, Origin::Socket, window, cx));
                    let said = match asked {
                        Err(why) => control::error(&why),
                        Ok(_) => {
                            let asked = self.model.move_ask(task).map(|(ask, ..)| ask.revision);
                            serde_json::json!({ "ok": true, "status": "pending", "revision": asked }).to_string()
                        }
                    };
                    let _ = reply.send(said);
                    continue;
                }
                Request::SettingsPropose { key, value, why } => {
                    // Answered in the conversation that proposed it: no other has a place to ask.
                    let Caller::Task(task) = self.caller(pass.as_ref()) else {
                        let _ = reply.send(control::error(
                            "settings_propose requires a live task pass: the user answers it in that task's conversation",
                        ));
                        continue;
                    };
                    let (now, value) = (now_ms(), value.to_string());
                    // The file's value of `key` now: the same proposed makes no card.
                    let current =
                        ottospace_core::settings::value_of(&config::settings_text().unwrap_or_default(), &key);
                    let refused = self.model.setting_refusal(task, &key, &value, now);
                    let asked = (key.clone(), value.clone());
                    // Sent all the same: a refused proposal counts against the hour.
                    self.dispatch(
                        Action::SettingPropose { task, key, value, why, current, now },
                        Origin::Socket,
                        window,
                        cx,
                    );
                    // Pending only if the one waiting is this one.
                    let pending = self
                        .model
                        .setting_asks
                        .of(task)
                        .filter(|p| refused.is_none() && (&p.key, &p.value) == (&asked.0, &asked.1));
                    let message = match (&refused, pending) {
                        (Some(why), _) => control::error(why),
                        (None, Some(p)) => {
                            serde_json::json!({ "ok": true, "status": "pending", "revision": p.revision }).to_string()
                        }
                        (None, None) => {
                            serde_json::json!({ "ok": true, "status": "same", "revision": null }).to_string()
                        }
                    };
                    let _ = reply.send(message);
                    continue;
                }
                Request::Settings => {
                    // A file there that cannot be read is not "no file": say so.
                    let Some(text) =
                        config::settings_text().or_else(|| config::settings_stamp().is_none().then(String::new))
                    else {
                        let _ = reply.send(control::error("settings.json could not be read"));
                        continue;
                    };
                    let mut seen = ottospace_core::settings::for_clients(&text);
                    let wrong = self.model.settings_wrong().into_iter().map(Into::into);
                    seen["wrong"].as_array_mut().map(|all| all.extend(wrong));
                    seen["ok"] = true.into();
                    seen["proposable"] = ottospace_core::setting_ask::PROPOSABLE.as_slice().into();
                    let _ = reply.send(seen.to_string());
                    continue;
                }
                Request::Note { task } => {
                    let _ = reply.send(self.serve_note(task));
                    continue;
                }
                Request::WeekFocus => {
                    let _ = reply.send(self.serve_focus());
                    continue;
                }
                Request::CalendarCall { in_call } => Some(Action::CallSeen { in_call, at: now_ms() }),
                // As the shell would report it: the shell's news, and its line on the bar.
                // An app pane with no window, as the user's pick or a client's.
                Request::AppFixture { name, user } => {
                    let id = 900_000 + self.model.panes.len() as u32;
                    let kind = Kind::App { window: id, title: name.clone(), bundle: None, name };
                    let origin = if user { Origin::User } else { Origin::Socket };
                    self.dispatch(Action::Open { kind, axis: Axis::Right, beside: None }, origin, window, cx);
                    None
                }
                Request::ActFixture { pane, window: on, target: [x, y, w, h], text, status } => {
                    let what = if text.is_some() { AppUse::Set } else { AppUse::Press };
                    match (caller, on) {
                        (ottospace_core::tasks::Caller::Task(task), Some(id)) => {
                            let target = Some(ottospace_core::Rect { x, y, w, h });
                            let step = ottospace_core::model::desktop::UseStep::Acted {
                                asked: self.looks.used_at(),
                                target,
                                typed: text,
                                status,
                                failed: None,
                            };
                            self.window_used(task, (id, what), step, window, cx);
                        }
                        (ottospace_core::tasks::Caller::Task(task), None) => {
                            let act = (task, self.ghosts.next_act());
                            let tells = agent_mode::Tells { what, right: false, typed: text, status };
                            self.ghost_act(
                                pane,
                                act,
                                tells,
                                Some(ottospace_core::Rect { x, y, w, h }),
                                true,
                                window,
                                cx,
                            )
                        }
                        _ => failure = Some("act_fixture needs a task's pass".into()),
                    }
                    None
                }
                Request::AxModeFixture { pane, already, filled } => {
                    failure = self.serve_ax_mode_fixture(pane, already, filled, window, cx).err();
                    None
                }
                Request::WindowFixture { pane, title, identifier, subrole, size, modal } => {
                    let new = pop_ups::Fixture { pane, title, identifier, subrole, size, modal };
                    failure = self.window_fixture(new, window, cx).err();
                    None
                }
                Request::SlotWindows { look } => {
                    self.slot_windows_fixture(look, window, cx);
                    None
                }
                // The dialog's Keep, as the user's act.
                Request::SlotMake { pane, slot } => {
                    self.dispatch(Action::SlotMake { pane, pid: 0, slot }, Origin::User, window, cx);
                    None
                }
                Request::WindowFixtureClose { window: id } => {
                    // An app pane's own (`app_fixture`): its window went, its app runs on.
                    let held =
                        self.model.panes.iter().find(|p| matches!(p.kind, Kind::App { window: w, .. } if w == id));
                    match (self.offer_fixtures.remove(&id), held.map(|p| p.id)) {
                        (Some(_), _) => {
                            drop(self.dispatch(Action::OfferGone { window: id }, Origin::System, window, cx))
                        }
                        (None, Some(pane)) => {
                            // It is gone from the fixture's look too, as a real look would find.
                            let fixtures = self.slot_fixtures.iter_mut().flat_map(|look| &mut look.windows);
                            let was = fixtures.into_iter().find(|seen| seen.window == id).cloned();
                            let look = self.slot_fixtures.iter_mut().find(|l| l.windows.iter().any(|s| s.window == id));
                            let look = look.map(|look| {
                                look.windows.retain(|seen| seen.window != id);
                                look.clone()
                            });
                            let gone = Action::WindowGone { pane, app_running: true, at: now_ms(), was };
                            drop(self.dispatch(gone, Origin::System, window, cx));
                            if let Some(look) = look {
                                drop(self.dispatch(Action::SlotWindows { look }, Origin::System, window, cx));
                            }
                        }
                        (None, None) => failure = Some(format!("no fixture window {id}")),
                    }
                    None
                }
                Request::ListenEnd { why } => {
                    match self.model.listen.on.as_ref().map(|on| on.id.clone()) {
                        Some(id) => {
                            self.dispatch(Action::ListenEnded { id, why, at: now_ms() }, Origin::System, window, cx);
                            self.broke(why.said().into());
                        }
                        None => failure = Some("no transcript is on".into()),
                    }
                    None
                }
                Request::RecordStart { dir } => {
                    let size = to_cg(window.bounds().size);
                    let id = ns_view(window).map(|view| unsafe { ottospace_mac::window::number(view) });
                    let started = match (&self.recording, id) {
                        (Some(_), _) => Err("already recording".to_string()),
                        (None, Some(id)) if id > 0 => record::start(id as u32, size, dir.into()),
                        (None, _) => Err("the window has no number".to_string()),
                    };
                    let answer = match started {
                        Ok(recording) => {
                            self.recording = Some(recording);
                            serde_json::json!({ "ok": true }).to_string()
                        }
                        Err(why) => control::error(&why),
                    };
                    let _ = reply.send(answer);
                    continue;
                }
                Request::RecordStop => {
                    let answer = match self.recording.take() {
                        Some(recording) => serde_json::json!({ "ok": true, "frames": recording.stop() }).to_string(),
                        None => control::error("not recording"),
                    };
                    let _ = reply.send(answer);
                    continue;
                }
                Request::AudioProbeStart => {
                    let started = match self.audio_probe {
                        Some(_) => Err("already hearing".to_string()),
                        None => listen_live::Probe::start(),
                    };
                    let answer = match started {
                        Ok(probe) => {
                            self.audio_probe = Some(probe);
                            serde_json::json!({ "ok": true }).to_string()
                        }
                        Err(why) => control::error(&why),
                    };
                    let _ = reply.send(answer);
                    continue;
                }
                Request::AudioProbeStop => {
                    let answer = match self.audio_probe.take() {
                        Some(probe) => {
                            let (buffers, failed) = probe.stop();
                            serde_json::json!({ "ok": true, "buffers": buffers, "failed": failed }).to_string()
                        }
                        None => control::error("not hearing"),
                    };
                    let _ = reply.send(answer);
                    continue;
                }
                // A test run only: the window narrower or wider. Later, as `fill_display` sizes it:
                // GPUI drops a resize AppKit reports while the app is borrowed.
                Request::WindowWidth { width } => {
                    if let Some(view) = ns_view(window).map(|view| view as usize) {
                        cx.spawn(async move |_, _| {
                            let view = view as *mut std::ffi::c_void;
                            // SAFETY: the window's own view, alive while its workspace is; the main thread.
                            if let Some(at) = unsafe { ottospace_mac::window::placement(view) } {
                                let frame = ottospace_core::ax::Frame { w: width.clamp(300., 4_000.), ..at.window };
                                unsafe { ottospace_mac::window::set_frame(view, frame) };
                            }
                        })
                        .detach();
                    }
                    None
                }
                // A test run only: the green button. The next tick takes the zoom it asks for.
                Request::ZoomPress {} => {
                    match ns_view(window).filter(|_| self.zoom_asks) {
                        // SAFETY: GPUI's own view, on the main thread.
                        Some(view) => {
                            if !unsafe { ottospace_mac::window::press_zoom(view) } {
                                failure = Some("the zoom was not turned into a fill".into());
                            }
                        }
                        // It would zoom the test's window over the user's screen.
                        None => failure = Some("the window's zoom does not fill the display".into()),
                    }
                    None
                }
                Request::AskFront { front } => {
                    self.dispatch(Action::AskFront { front }, Origin::System, window, cx);
                    None
                }
                // A test run only: modifier changes, as the user's in another app.
                Request::ModifierFlags { changes } => {
                    self.modifier_changes(changes, window, cx);
                    None
                }
                // A test run only: Right Option alone, as the user's.
                Request::OptionKey { down, at, shift } => {
                    self.dictate_key(down, at.unwrap_or_else(now_ms), shift, window, cx);
                    None
                }
                Request::Pinch { x, y, magnification, by } => {
                    let origin = by.map_or(Origin::Socket, |control::By::User| Origin::User);
                    self.pinch(point(px(x), px(y)), magnification, origin, window, cx);
                    None
                }
                // A test run only: made-up displays, from now on in place of the real ones.
                Request::DisplaysSet { displays, main } => {
                    let displays: Vec<_> = (displays.into_iter())
                        .map(|d| ottospace_core::model::displays::Display {
                            uid: d.uid,
                            frame: ottospace_core::ax::Frame::new(d.frame[0], d.frame[1], d.frame[2], d.frame[3]),
                            scale: d.scale,
                            visible: d.visible.map(|[x, y, w, h]| ottospace_core::ax::Frame::new(x, y, w, h)),
                        })
                        .collect();
                    let main = main.or_else(|| displays.first().map(|d| d.uid.clone()));
                    self.displays_made_up = true;
                    self.dispatch(Action::SetDisplays { displays, main }, Origin::System, window, cx);
                    None
                }
                // A test run only: as macOS says it; the next tick kicks GPUI to draw again.
                Request::DisplayChange => {
                    display::note_change();
                    None
                }
                Request::UiGallery { on, page } => {
                    self.gallery = on.then_some(page);
                    cx.notify();
                    None
                }
                Request::Trace => {
                    let _ = reply.send(serde_json::json!({ "ok": true, "trace": trace::jsonl() }).to_string());
                    continue;
                }
            };
            // What the core would drop because a client sent it is an error, not a silent ok.
            let refused = action.as_ref().and_then(|action| self.model.refusal(action, Origin::Socket));
            if let Some(why) = refused {
                failure = Some(why.into());
            } else if let Some(action) = action {
                let effects = self.dispatch(action, Origin::Socket, window, cx);
                // A terminal pane with no shell behind it: say so instead of replying ok.
                let dead = effects.iter().any(|e| match e {
                    Effect::Opened(id) => {
                        self.model.pane(*id).is_some_and(|p| p.kind == Kind::Terminal)
                            && !self.terminals.contains_key(id)
                    }
                    _ => false,
                });
                // A picked app that could not be hosted: `open_app` left the reason in `error`.
                let picked = |e: &Effect| matches!(e, Effect::HostPicked { .. } | Effect::LaunchApp { .. });
                let unhosted = effects.iter().any(picked) && self.error.is_some();
                if dead || unhosted {
                    // Its own, never what an earlier step left.
                    self.swap_origin(self.input);
                    let own = self.served.clone().flatten().map(|own| own.text);
                    let picked = self.error.clone().filter(|_| unhosted);
                    failure = own.or(picked).or(Some("the shell did not start".into()));
                }
            }
            match failure {
                Some(message) => drop(reply.send(control::error(&message))),
                None => self.answer(reply, caller, window, cx),
            }
        }
    }

    /// A point in a terminal pane (default: the focused one), given in cells from its top-left, in
    /// window points.
    fn cell_position(&self, pane: Option<PaneId>, x: f32, y: f32) -> Result<(PaneId, gpui::Point<Pixels>), String> {
        let id = pane.or(self.model.focused).filter(|id| self.terminals.contains_key(id)).ok_or("no terminal pane")?;
        let bounds = self.cells.get(&id).map(|c| c.get()).filter(|b| b.size.width > px(1.)).ok_or("not laid out")?;
        Ok((id, terminal::grid_origin(bounds.origin, self.scale) + point(self.cell.width * x, self.cell.height * y)))
    }

    /// The inbox as JSON rows: each task with the group it is listed under.
    fn inbox(&self) -> Vec<serde_json::Value> {
        let named = self.model.briefing().names;
        let row = |(group, task): (Group, &Task)| {
            let mut row = serde_json::json!(task);
            row["group"] = serde_json::json!(group);
            row["state"] = serde_json::json!(task.shown());
            // `name`: as drawn. A summarizer's name the row does not show (`summarize.task_names` off) is left out.
            let shown = task.shown_name(named);
            if shown == task.title {
                if let Some(row) = row.as_object_mut() {
                    row.remove("name");
                }
            } else {
                row["name"] = serde_json::json!(shown);
            }
            row
        };
        self.model.task_inbox().into_iter().map(row).collect()
    }

    /// The Repos section as laid out: each repository's `name` and `path` with its `header`,
    /// whether it is drawn `folded` (then its name's `dot`; null while unfolded or all idle), and its
    /// `rows` (a checkout's `path`, `branch`, `default`, `label`, its dot's `activity` and whether a
    /// commit's pulse plays) each with its `row`. Rects are in window points, scrolled out of view
    /// or not; null while the section is not drawn (a folded repository's rows too). A test run's
    /// `name_cut`.
    fn repos_bar(&self) -> Vec<serde_json::Value> {
        let marks = self.marks.borrow();
        let drawn = |mark: Mark| marks.get(&mark).copied().map(rect);
        let (mut index, looks) = (0, self.model.repo_looks(now_ms()));
        let group = |(n, repo): (usize, &Repo)| {
            let row = |checkout: Checkout| {
                let Look { dot, done, .. } = looks.rows[index];
                // Its pull request by numbers and kinds: no title, name or link.
                let pr = self.model.checkout_pr(&checkout.path).map(ottospace_core::prs::Pr::summary);
                let mut row = serde_json::json!(checkout);
                row["pr"] = serde_json::json!(pr);
                row["merged"] = serde_json::json!(self.model.checkout_merged(&checkout.path).map(|pr| pr.number));
                // Ready to delete (`worktree_done`): × in its dot's place.
                row["done"] = done.into();
                let drawn = drawn(Mark::Checkout(index));
                // A folded row draws no dot, nor one with ×: no pulse plays on it.
                let pulsing = dot.pulse.is_some() && drawn.is_some() && !done;
                (row["activity"], row["pulsing"]) = (serde_json::json!(dot.activity), pulsing.into());
                row["row"] = serde_json::json!(drawn);
                index += 1;
                row
            };
            let rows: Vec<serde_json::Value> = repo.checkouts().into_iter().map(row).collect();
            let at = marks.get(&Mark::Repo(n)).copied();
            let (header, folded) = (at.map(rect), self.model.repo_folded(repo));
            // Its name's dot while folded: null while unfolded or every checkout is idle.
            let dot = looks.names[n].map(|dot| dot.activity);
            // Test runs only: its name's box and shaped width (`cut_text`).
            let name_cut = cut_drawn(&repo.name, at);
            // The group's folder it is drawn under, if any.
            let group = self.model.repo_dirs.group_of(&repo.path).map(|dir| &dir.path);
            // Its tasks at work and the most that may be: null without a limit of its own.
            let running = self.model.repo_running(&repo.path);
            serde_json::json!({
                "name": repo.name, "path": repo.path, "group": group, "header": header, "folded": folded, "dot": dot,
                "running": running,
                "rows": rows,
                "name_cut": name_cut,
            })
        };
        self.model.repos.iter().enumerate().map(group).collect()
    }

    /// The Sessions group as drawn, and how often sessions were read: `reads` stays 0 while
    /// reading is off (`"sessions": false`) or the Tasks section was never open.
    fn sessions_bar(&self) -> serde_json::Value {
        let mut bar = serde_json::json!(self.model.sessions_bar());
        bar["reads"] = serde_json::json!(self.sessions.as_ref().map_or(0, sessions::Poller::reads));
        bar["enabled"] = serde_json::json!(self.sessions.is_some());
        // Rounds that looked only at adopted sessions' files, with the section closed.
        bar["slow_reads"] = serde_json::json!(self.sessions.as_ref().map_or(0, sessions::Poller::slow_reads));
        bar
    }

    /// Asks for the sessions to be read again when it is time, and takes in what was found.
    /// The reading itself is on the poller's thread.
    fn poll_sessions(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = now_ms();
        // Read for the Tasks section, a session's space, the Repos section's dots and a code city's agents.
        // A session's space on show lists them as Tasks does: its watch and the counts need them.
        let tasks = self.model.sidebar() == Some(Section::Tasks) || self.model.shows_session();
        let city = self.model.empty_places().into_iter().any(|at| self.model.city_at(at).is_some())
            || self.model.behind_tab().is_some()
            // The Curtain picks its city by them.
            || self.model.curtain.is_some();
        // And the side rail's list of checkouts, its agents first.
        let open = tasks || self.model.sidebar() == Some(Section::Repos) || city || self.model.rail_places_shown();
        // The agent CLIs our panes run, by their processes alone: a city's agents, no setting
        // needed. Read only while a city is on show; told only when they change.
        let due = self.pane_agents_read.is_none_or(|at| at.elapsed() >= Duration::from_secs(1));
        if due || !city {
            self.pane_agents_read = Some(Instant::now());
        }
        let read = if city && due { pane_runners(&self.terminals) } else { Vec::new() };
        let in_panes: Vec<ottospace_core::sessions::PaneAgent> = (read.into_iter())
            .map(|(pane, runner, _, cwd)| ottospace_core::sessions::PaneAgent {
                pane,
                runner: runner.name().to_string(),
                cwd: cwd.to_string_lossy().into_owned(),
            })
            .collect();
        if (due || !city) && in_panes != self.pane_agents {
            self.pane_agents = in_panes.clone();
            self.dispatch(Action::PaneAgents { found: in_panes }, Origin::System, window, cx);
            cx.notify();
        }
        // A watched conversation on show: is its holder an agent an earlier ottospace left?
        let watched = self.model.talk_lane().and_then(|lane| self.model.chat(&lane));
        let watched = watched.is_some_and(|chat| chat.transcript.watched && !chat.transcript.live);
        self.strays.note(self.drawer.native.values().filter_map(|native| native.pid()));
        if let Some(strays) = self.strays.poll(watched) {
            self.dispatch(Action::SessionStrays { strays }, Origin::System, window, cx);
            cx.notify();
        }
        if tasks != self.sessions_tasks && open {
            // Tasks opened or closed into Repos: read again now.
            self.sessions_tasks = tasks;
            if let Some(poller) = &mut self.sessions {
                poller.again();
            }
        }
        if !self.sessions_quiet_told {
            self.sessions_quiet_told = true;
            let live = config::live();
            self.dispatch(Action::SessionQuiet { ms: live.quiet_ms() }, Origin::System, window, cx);
            // Read whatever the flag: one turned on later must not write over them.
            let hidden = sessions::hidden_read();
            if !hidden.is_empty() {
                self.dispatch(Action::SetHiddenSessions { hidden }, Origin::System, window, cx);
            }
            self.dispatch(set_agents(), Origin::System, window, cx);
            // Then what each CLI offers now, in the background.
            self.dispatch(Action::RecheckModels { told: false }, Origin::System, window, cx);
        }
        // Closed, only the sessions that tasks still follow are looked at, and only their files.
        let Some(poller) = &mut self.sessions else { return };
        let model = &self.model;
        let terminals = &self.terminals;
        let panes = || pane_runners(terminals);
        // Then a few never read for their pull requests: tasks done before those were kept.
        let work = || [model.worked_sessions(), model.unread_prs()].concat();
        poller.ask(open, || model.followed_sessions(), work, panes, now, day_start(now));
        let (read, stopped) = (poller.take(), poller.stopped());
        let (mut found, mut seen, mut worked, mut in_panes) = (None, None, Vec::new(), None);
        for read in read {
            match read {
                sessions::Read::Found(list) => found = Some(list),
                sessions::Read::Seen(list) => seen = Some(list),
                sessions::Read::Work(list) => worked.extend(list),
                sessions::Read::InPanes(list) => in_panes = Some(list),
            }
        }
        if let Some(found) = in_panes {
            // The time too: a session's turn is counted from it.
            self.dispatch(Action::Tick { now }, Origin::System, window, cx);
            self.dispatch(Action::SessionsInPanes { found }, Origin::System, window, cx);
            cx.notify();
        }
        let at_work = if worked.is_empty() { Vec::new() } else { self.model.worked_sessions() };
        for sessions::Worked { work, cwd, prs, gone } in worked {
            let is_at_work = at_work.iter().any(|(runner, id, _)| (runner, id) == (&work.runner, &work.session));
            // One at work with no file yet may have one later.
            if gone && is_at_work {
                continue;
            }
            if let Some(linked) = self.model.session_prs(&work.runner, &work.session, prs) {
                self.dispatch(linked, Origin::System, window, cx);
            }
            if is_at_work {
                self.dispatch(Action::SessionWork { work, cwd }, Origin::System, window, cx);
                cx.notify();
            }
        }
        if let Some(seen) = seen {
            // Adopted tasks follow their sessions by this, with the section closed.
            self.dispatch(Action::Tick { now }, Origin::System, window, cx);
            self.dispatch(Action::SessionsSeen { seen }, Origin::System, window, cx);
            cx.notify();
        }
        // What was found is shown, and acted on, only while it is fresh: it is read while the
        // section is open, so when the section closes (or the reader is gone) the list is
        // emptied. Nothing then reads or adopts a session by what it was doing a while ago.
        let found = if open && !stopped { found } else { self.sessions_listed.then(Vec::new) };
        if let Some(found) = found {
            self.sessions_listed = open && !stopped;
            // The time too: ages and the range are counted from it.
            self.dispatch(Action::Tick { now }, Origin::System, window, cx);
            // Whichever section asked, one list: the counts, the cards and the city read the same.
            self.dispatch(Action::SetSessions { found, day: day_start(now) }, Origin::System, window, cx);
            cx.notify();
        }
        if stopped && !self.sessions_stopped {
            self.sessions_stopped = true;
            self.error =
                Some("sessions: the reader stopped; sessions are not listed until Taloplex starts again".into());
            cx.notify();
        }
    }

    fn tasks_bar(&self) -> serde_json::Value {
        let sections = self.model.task_sections(now_ms());
        let undo = self.model.undo_offer.map(|offer| offer.moved.title());
        serde_json::json!({ "empty": sections.is_empty(), "undo": undo, "sections": sections })
    }

    /// Replies when a line of a terminal pane's text matches `pattern`, or with an error at the
    /// time limit. Polls: the terminal has no "new output" event to wait on.
    fn wait(
        &self,
        pane: Option<PaneId>,
        pattern: &str,
        timeout_ms: Option<u64>,
        pass: Option<pass::Pass>,
        reply: Sender<String>,
        cx: &mut Context<Self>,
    ) {
        // Resolved once: none named, the focused one, which a task's agent may read only in its
        // own workspace (`pane_reads`), as any pane.
        let Some(id) = pane.or(self.model.focused).filter(|id| self.terminals.contains_key(id)) else {
            return drop(reply.send(control::error("no terminal pane to wait on")));
        };
        if let Err(why) = self.model.pane_reads(id, self.caller(pass.as_ref())) {
            return drop(reply.send(control::error(&why)));
        }
        let regex = match regex::Regex::new(pattern) {
            Ok(regex) => regex,
            Err(err) => return drop(reply.send(control::error(&err.to_string()))),
        };
        // Capped: nothing tells this task that its client went away.
        let limit = Duration::from_millis(timeout_ms.unwrap_or(10_000).min(MAX_WAIT_MS));
        let start = Instant::now();
        cx.spawn(async move |this, cx| {
            let message = loop {
                // Asked again each time: the pane may have left the workspace, or the agent ended.
                let text = this.update(cx, |this, _| {
                    let caller = this.caller(pass.as_ref());
                    this.model.pane_reads(id, caller).map(|()| this.terminals.get(&id).map(|t| t.text(true)))
                });
                let Ok(text) = text else { break control::error("Taloplex is closing") };
                let text = match text {
                    Ok(text) => text,
                    Err(why) => break control::error(&why),
                };
                let Some(text) = text else { break control::error(&format!("pane {id} closed")) };
                // Line by line, so `^done$` skips the echoed command, which starts with the prompt.
                if let Some(line) = text.lines().find(|line| regex.is_match(line)) {
                    break serde_json::json!({ "ok": true, "pane": id, "line": line }).to_string();
                }
                if start.elapsed() >= limit {
                    trace::record("timeout", serde_json::json!({ "what": "wait", "pane": id }));
                    break control::error(&format!("no match for the pattern in {} ms", limit.as_millis()));
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            };
            let _ = reply.send(message);
        })
        .detach();
    }

    /// Why `caller`'s key does nothing now: any client's (`key_refusal`), or this one's where it would
    /// land (`key_types`). Under the labels no key reaches a pane: a letter goes by the control it
    /// chooses, and Esc and ⌫ always do.
    fn client_key_refusal(&self, key: &Keystroke, caller: Caller) -> Option<String> {
        if let Some(why) = self.key_refusal(key) {
            return Some(why.to_string());
        }
        if let Some(sneak) = &self.model.sneak {
            let Some(SneakKey::Type(letter)) = sneak_key(&key.key) else { return None };
            let chosen = sneak.chooses(letter);
            let access = self.model.key_access(caller);
            return access.and_then(|()| chosen.map_or(Ok(()), |id| self.model.control_access(&id, caller))).err();
        }
        // ⌘⇧W closes the whole tab, not only the pane the user is in.
        let closes = key.modifiers == (Modifiers { shift: true, ..Modifiers::command() }) && key.key == "w";
        let tab = || if closes { self.model.tab_closes(None, caller) } else { Ok(()) };
        self.model.key_types(caller).and_then(|()| tab()).err()
    }

    /// Why a client's key is not pressed: under the user's labels it types a label or leaves,
    /// and nothing else (its ⌘ shortcut would end the mode, and the user's next letter reach a
    /// terminal); under the quit question it answers (↵, Q, Esc), and nothing else.
    fn key_refusal(&self, key: &Keystroke) -> Option<&'static str> {
        if self.model.sneak.is_some() && !sneak::takes(key) {
            return Some(sneak::ON);
        }
        // A client's letter of a label in another app: only the user presses there.
        if let Some(SneakKey::Type(letter)) = sneak_key(&key.key).filter(|_| self.model.sneak.is_some()) {
            let typed = Action::SneakType { text: letter.to_string() };
            if let Some(why) = self.model.refusal(&typed, Origin::Socket) {
                return Some(why);
            }
        }
        if let Some(confirm) = &self.model.confirm {
            let why = match () {
                _ if confirm.destroys() => ottospace_core::repos::DELETE_USERS,
                _ if !confirm.review.is_empty() => ottospace_core::model::pr_post::USERS_ALONE,
                _ if confirm.runs_config_ts() => ottospace_core::model::config_ts::USERS_ALONE,
                _ => CONFIRM_UP,
            };
            return self.confirm_answer(key, Origin::Socket).is_none().then_some(why);
        }
        // ⌘V into a terminal: the user's clipboard, theirs alone to paste (`Action::Paste`).
        let cmd = key.modifiers == Modifiers::command();
        if let Some(pane) =
            self.model.keyboard_terminal().filter(|_| cmd && key.key == "v" && self.model.field().is_none())
        {
            let paste = Action::Paste { pane, amount: clip::Amount::default() };
            if let Some(why) = self.model.refusal(&paste, Origin::Socket) {
                return Some(why);
            }
        }
        // A file the user edits: what changes or saves it is theirs alone, typing too.
        if self.model.keyboard_editor().is_some() && self.model.field().is_none() {
            let m = key.modifiers;
            let types = !m.control && !m.platform && (key.key.chars().count() == 1 || key.key == "space");
            let input = ottospace_core::caret::Input::Type { text: String::new(), over: None, mark: false };
            let action = match types {
                true => Action::ViewerInput { input, at: 0 },
                false => Action::ViewerKey { key: viewer::with_mods(key) },
            };
            if let Some(why) = self.model.refusal(&action, Origin::Socket) {
                return Some(why);
            }
        }
        // The clone dialog types, moves and clones for the user alone.
        if self.model.clone.is_some() {
            return Some(ottospace_core::clone::USERS_ALONE);
        }
        // The palette types, moves and runs for the user alone.
        self.model.palette.is_some().then_some(ottospace_core::commands::USERS_ALONE)
    }

    /// Presses `keystrokes` as if typed, once this update is done, then replies with the state.
    /// `origin`: the client, or in a test run the user.
    fn press(
        &self,
        keystrokes: Vec<Keystroke>,
        origin: Origin,
        caller: Caller,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let labelled = |cx: &App| this.read_with(cx, |this, _| this.model.sneak.is_some()).unwrap_or(false);
            let client = origin == Origin::Socket;
            // The key handlers run as for a real key, outside this call, but the client presses.
            let before = this.update(cx, |this, _| this.swap_origin(origin));
            let mut refused = None;
            for keystroke in keystrokes {
                let was = labelled(cx);
                if client {
                    refused = this.read_with(cx, |this, _| this.client_key_refusal(&keystroke, caller)).unwrap_or(None);
                }
                if refused.is_some() {
                    break;
                }
                // A text field takes typed text through the input handler its last frame set:
                // draw one first, as between real keys, so a field the key before opened is there.
                if this.read_with(cx, |this, _| this.model.field().is_some()).unwrap_or(false) {
                    window.draw(cx).clear();
                }
                chat_trace::mark("dispatch_key", || serde_json::json!({}));
                window.dispatch_keystroke(keystroke, cx);
                chat_trace::mark("dispatched", || serde_json::json!({}));
                // The keys after the one that ended sneak mode were for labels, not a terminal.
                if client && was && !labelled(cx) {
                    break;
                }
            }
            // Socket keys bypass AppKit's post-key draw. Test the final state of the batch.
            if refused.is_none() && gpui::early_draw_enabled() && std::env::var_os("OTTOSPACE_E2E").is_some() {
                window.defer(cx, |window, cx| window.draw_after_input(cx));
            }
            // Gone: the reply is dropped with the closure, and the client is told the app is closing.
            let _ = this.update(cx, |this, cx| {
                this.swap_origin(before.unwrap_or(Origin::User));
                match refused {
                    Some(why) => drop(reply.send(control::error(&why))),
                    None => this.answer(reply, caller, window, cx),
                }
            });
        });
    }

    /// For tests: each of `keystrokes` as a key held down, repeating, then replies with the
    /// state. A key that types goes through the window's own `keyDown:`, never posted, as
    /// `inject`. A ⌘ shortcut reaches GPUI through the input method, which tells it of no repeat
    /// and takes no event the system did not queue: it is pressed as `press` does, while
    /// `key_repeating` says it is held.
    fn hold(
        &self,
        keystrokes: Vec<Keystroke>,
        origin: Origin,
        caller: Caller,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = ns_view(window) else {
            return drop(reply.send(control::error("no window to send the key to")));
        };
        cx.spawn_in(window, async move |this, cx| {
            let before = this.update(cx, |this, _| this.swap_origin(origin));
            let mut refused = None;
            for key in keystrokes {
                let was = this.read_with(cx, |this, _| this.model.sneak.is_some()).unwrap_or(false);
                if origin == Origin::Socket {
                    refused = this.read_with(cx, |this, _| this.client_key_refusal(&key, caller)).unwrap_or(None);
                }
                // A frame first, as between a press and its repeat: the keys go to what it drew.
                if refused.is_some() || cx.update(|window, cx| window.draw(cx).clear()).is_err() {
                    break;
                }
                let m = key.modifiers;
                let sent = if m.platform {
                    let pressed = |window: &mut Window, cx: &mut App| {
                        ottospace_mac::window::while_held(|| window.dispatch_keystroke(key.clone(), cx));
                    };
                    cx.update(pressed).is_ok()
                } else {
                    unsafe { ottospace_mac::window::send_held_key(view, &key.key, m.control, m.alt, m.shift) }
                };
                if !sent {
                    refused = Some(format!("no key to hold down: {}", key.key));
                    break;
                }
                // As `press`: a client's keys after the one that ended sneak mode were for labels.
                let labelled = this.read_with(cx, |this, _| this.model.sneak.is_some()).unwrap_or(false);
                if origin == Origin::Socket && was && !labelled {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| drop(this.swap_origin(before.unwrap_or(Origin::User))));
            match refused {
                Some(why) => drop(reply.send(control::error(&why))),
                None => drop(this.update_in(cx, |this, window, cx| this.answer(reply, caller, window, cx))),
            }
        })
        .detach();
    }

    /// `mouse` as the press, release or move `action` asks for. A press holds the button until
    /// the release, and a move in between is a drag.
    fn pointer(&mut self, action: MouseAction, mouse: Mouse) -> Mouse {
        let kind = match action {
            MouseAction::Down => MouseKind::Down,
            MouseAction::Move if self.held => MouseKind::Drag,
            MouseAction::Move => MouseKind::Move,
            MouseAction::Up => MouseKind::Up,
            // The wheel, and the pointer leaving or coming back: as the caller made it.
            MouseAction::Wheel | MouseAction::Exit | MouseAction::Enter => mouse.kind,
        };
        self.held = match action {
            MouseAction::Down => true,
            MouseAction::Up => false,
            _ => self.held,
        };
        Mouse { kind, ..mouse }
    }

    /// A client that pressed and went away must not leave the button down: after `POINTER_IDLE`
    /// with no `mouse` request, releases it outside the window, where nothing is dropped.
    fn release_later(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(POINTER_IDLE).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if !std::mem::take(&mut this.held) {
                    return;
                }
                let (kind, clicks, off) = (MouseKind::Up, 1, false);
                let up = Mouse { kind, x: -1.0, y: -1.0, clicks, cmd: off, ctrl: off, alt: off, shift: off };
                this.inject(vec![up], Origin::Socket, Caller::Anyone, std::sync::mpsc::channel().0, window, cx);
            });
        })
    }

    /// Hands pointer events to the window's own AppKit handlers, as the system does, then replies
    /// with the state. (GPUI's `Window::dispatch_event` cannot be called from here: its return
    /// type is private.) A frame is drawn before each, as between real events: GPUI finds what
    /// is under the pointer in the last frame drawn. The events are never posted: no other app's
    /// window gets them, and the real pointer stays where it is.
    fn inject(
        &self,
        events: Vec<Mouse>,
        origin: Origin,
        caller: Caller,
        reply: Sender<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = ns_view(window) else {
            return drop(reply.send(control::error("no window to send the pointer to")));
        };
        // A task of its own: the handlers update the app, which this update holds.
        cx.spawn_in(window, async move |this, cx| {
            // The handlers run outside any call of ours: `origin` is the sender until the last one.
            let before = this.update(cx, |this, _| {
                this.injected = true;
                this.swap_origin(origin)
            });
            let mut made = true;
            // Measurement (`scripts/chat-latency`): as real input, no frame drawn around the events.
            let draw = std::env::var_os("OTTOSPACE_INJECT_NO_DRAW").is_none();
            for event in events {
                // An error: the window is gone, and `view` with it.
                if draw && cx.update(|window, cx| window.draw(cx).clear()).is_err() {
                    break;
                }
                made = unsafe { ottospace_mac::window::send_mouse(view, event) };
                if !made {
                    break;
                }
            }
            if draw {
                let _ = cx.update(|window, cx| window.draw(cx).clear());
            }
            let _ = this.update(cx, |this, _| {
                this.injected = false;
                this.swap_origin(before.unwrap_or(Origin::User));
            });
            match made {
                true => drop(this.update_in(cx, |this, window, cx| this.answer(reply, caller, window, cx))),
                false => drop(reply.send(control::error("the pointer event could not be made"))),
            }
        })
        .detach();
    }

    /// State as JSON: the model, plus each pane's drawn bounds `[x, y, w, h]` in window points.
    fn snapshot(&self, window: &Window, cx: &App) -> String {
        self.state(window, cx).to_string()
    }

    fn state(&self, window: &Window, cx: &App) -> serde_json::Value {
        let parking = display::parking_spot(window.scale_factor() as f64);
        let hosted: BTreeMap<PaneId, [f64; 4]> = self
            .hosted
            .iter()
            .filter_map(|(id, h)| {
                h.window.frame().map(|f| (*id, [f.origin.x, f.origin.y, f.size.width, f.size.height]))
            })
            .collect();
        let crop: BTreeMap<PaneId, f64> = self.hosted.iter().map(|(id, h)| (*id, h.crop)).collect();
        let frame = window.bounds();
        let frame: [f32; 4] =
            [frame.origin.x.into(), frame.origin.y.into(), frame.size.width.into(), frame.size.height.into()];
        // Only panes of the tab on show are drawn; a background pane's last bounds are stale, and
        // so are all while zoomed out (`zoom_out`).
        let drawn = if self.model.zoom.is_some() { Vec::new() } else { self.state_panes() };
        let drawn_rects = |cells: &HashMap<PaneId, Rc<Cell<Bounds<Pixels>>>>| -> BTreeMap<PaneId, [f32; 4]> {
            cells
                .iter()
                .filter(|(id, _)| drawn.contains(id))
                .map(|(id, cell)| {
                    let b = cell.get();
                    (*id, [b.origin.x.into(), b.origin.y.into(), b.size.width.into(), b.size.height.into()])
                })
                .collect()
        };
        let (bounds, frames) = (drawn_rects(&self.cells), drawn_rects(&self.frames));
        let marks = self.marks.borrow();
        let marked = |key: fn(PaneId) -> Mark| -> BTreeMap<PaneId, [f32; 4]> {
            drawn.iter().filter_map(|id| Some((*id, rect(*marks.get(&key(*id))?)))).collect()
        };
        // By place in `state.tabs`: null for a tab not drawn (one row shows one space's tabs).
        let tabs: Vec<Option<[f32; 4]>> =
            (0..self.model.bar_tabs()).map(|place| marks.get(&Mark::Tab(place)).copied().map(rect)).collect();
        let spaces: Vec<Option<[f32; 4]>> = (0..self.model.shown_spaces().len())
            .map(|place| marks.get(&Mark::Space(place)).copied().map(rect))
            .collect();
        let previews = self.hosted.iter().map(|(id, h)| (*id, h.preview.clone())).collect();
        let shown = drawn_rects(&previews);
        let terminals: BTreeMap<PaneId, serde_json::Value> = self
            .terminals
            .iter()
            .map(|(id, t)| {
                let (cols, rows) = t.grid_size();
                let (display_offset, history) = t.scrollback();
                let terminal = serde_json::json!({
                    "cols": cols, "rows": rows, "lines": t.lines(),
                    // Lines scrolled back from the bottom, and lines of history kept.
                    "display_offset": display_offset, "history": history,
                    // What ⌘C would copy.
                    "selection": t.selected_shown(),
                    // Its first and last cell as [line, column], line 0 the top of the screen and
                    // negative in history.
                    "selection_range": t.selection_range(),
                    "visual_cursor": t.visual_cursor(),
                    // Test runs only: the spans drawn with a style, e.g. dim or underlined.
                    "styled": std::env::var_os("OTTOSPACE_E2E").map(|_| t.styled()),
                });
                (*id, terminal)
            })
            .collect();
        let status = self.notice_replied();
        // Home's own tab, after all the others, is no tab of the bar: `tabs` leaves it out, and
        // `active` is null while Home is on show.
        let mut model = serde_json::to_value(&self.model).unwrap_or_default();
        // The editor on a message is of no pane.
        if std::env::var_os("OTTOSPACE_E2E").is_none()
            && let Some(viewers) = model.get_mut("viewers").and_then(serde_json::Value::as_object_mut)
        {
            for own in [ottospace_core::model::editor::DRAFT, ottospace_core::model::rail_review::RAIL] {
                viewers.remove(&own.to_string());
            }
        }
        // What the user types in Go to may be an address with a token (`Model::field_hidden`).
        if self.model.palette.as_ref().is_some_and(|palette| palette.goto.is_some()) {
            model["palette"]["query"] = "".into();
        }
        // A brief in the new-task box is an agent's words, whatever has the keyboard.
        if self.model.brief_boxed() {
            model["compose"] = "".into();
        }
        let bar = self.model.bar_tabs();
        if let Some(tabs) = model.get_mut("tabs").and_then(serde_json::Value::as_array_mut) {
            tabs.truncate(bar);
        }
        if self.model.active >= bar {
            model["active"] = serde_json::Value::Null;
        }
        let mut tab_panes = self.model.tab_panes();
        tab_panes.truncate(bar);
        let unfilled: Vec<serde_json::Value> = self
            .model
            .unfilled
            .iter()
            .map(|empty| {
                serde_json::json!({
                    "pane": empty.pane, "why": empty.why,
                    "open": self.controls.bounds(&format!("unfilled-open:{}", empty.pane)).map(rect),
                })
            })
            .collect();
        let mut state = serde_json::json!({
            "ok": true,
            "mode": self.model.mode(),
            // Where the keyboard is: a pane, the list, a rail's cell, the drawer.
            "focus": self.model.focus_target(),
            "state": model,
            "bounds": bounds,
            // Each drawn pane's bounds inside its border.
            "frames": frames,
            // Each drawn pane's header (the handle a drag moves it by) and the × in it, and each
            // tab on the bar by place.
            "headers": marked(Mark::Header),
            // Each drawn pane's header text (`pane_title`).
            "titles": drawn.iter().filter_map(|id| Some((*id, self.pane_title(self.model.pane(*id)?)))).collect::<BTreeMap<_, _>>(),
            "closes": marked(Mark::Close),
            "tabs": tabs,
            // Each space of the top row, by its place there.
            "space_rects": spaces,
            // Where the item carried by a reorder drag lands: its bar, while one is carried.
            "reorder_bar": self.controls.bounds("reorder-bar").map(rect),
            // The agent chip, or null: the selected space's conversation while it is closed.
            "agent_chip": self.chip_snapshot(),
            // The left column's title strip, and the open section's header (null: none open).
            "strip": marks.get(&Mark::Strip).copied().map(rect),
            "bar_header": marks.get(&Mark::BarHeader).copied().map(rect),
            // The side overlays as drawn, at rest: the sidebar's and the drawer's
            // place over the panes, also while a closed one slides back; null once in.
            "overlays": {
                "sidebar": marks.get(&Mark::Overlay(true)).copied().map(rect),
                "drawer": marks.get(&Mark::Overlay(false)).copied().map(rect),
                // The new-task box centred over them (`compose_centred`).
                "box": marks.get(&Mark::CentredBox).copied().map(rect),
            },
            // Zoomed out, or zooming back in: each tile as drawn, by tab id. Else null.
            "zoom_tiles": (!self.zooming.tiles.borrow().is_empty()).then(|| {
                self.zooming.tiles.borrow().iter().map(|(id, b)| (id.to_string(), rect(*b))).collect::<BTreeMap<_, _>>()
            }),
            // The Tasks rail cell's needs-you dot (null: not drawn).
            "tasks_dot": marks.get(&Mark::SectionDot(Section::Tasks)).copied().map(rect),
            // The Routines rail cell's, while one changed since armed (null: not drawn).
            "routines_dot": marks.get(&Mark::SectionDot(Section::Routines)).copied().map(rect),
            // While a pane is dragged: the pane a drop would land on and the zone of it, both
            // null over anything else. Null with no drag.
            "drag": cx.has_active_drag().then(|| serde_json::json!({
                "target": self.drop_at.map(|(target, _)| target),
                "zone": self.drop_at.map(|(_, zone)| zone),
            })),
            // Each drawn app pane's preview: the part of the window it shows, where it is drawn.
            "shown": shown,
            "tab_panes": tab_panes,
            // ottospace's own window frame, so a test can turn pane bounds into screen positions.
            "window": frame,
            // The displays, left to right, by place: no uid or name, which would name the user's hardware.
            "displays": self.model.displays().iter().enumerate().map(|(id, d)| serde_json::json!({
                "id": id, "frame": [d.frame.x, d.frame.y, d.frame.w, d.frame.h], "scale": d.scale,
                "main": self.model.main_display() == Some(id),
            })).collect::<Vec<_>>(),
            // Whether that window has the keyboard: a user's wheel over a parked app pane enters only then.
            "window_active": window.is_window_active(),
            // Where parked windows go, so a test can tell "parked" from "moved somewhere".
            "parking": [parking.x, parking.y],
            // The registered return key, or null if there is none.
            "return_key": RETURN_KEY.get(),
            // Which build this is, short: "0.1.0 · a4a2582". About and the status bar's hover give it in full.
            "version": version_tag(env!("CARGO_PKG_VERSION"), option_env!("OTTOSPACE_COMMIT")),
            // The terminal font in use, and the size of one character cell in points.
            "font": terminal::font_in_use(),
            "cell": [f32::from(self.cell.width), f32::from(self.cell.height)],
            // What the last step said (a client's refusal is here alone, never on the user's bar),
            // else what the toast says, or null. Not `error`: that key means the request failed.
            "notice": status.as_ref().map(Notice::public_text),
            // Its level: `info` (a restart to ask for), `warning` (a move that did nothing),
            // `meeting` (a meeting started: `notice` is "Meeting started") or `error`.
            "notice_level": status.as_ref().map(Notice::level),
            // The toast as drawn: its cards, and how far in while it comes or goes. Null: none.
            "toast": self.toast_snapshot(),
            // Where each draft's row of the quit question is drawn, by its place in `confirm.unsent`.
            "quit_rows": self.quit_rows(),
            // Where the question's buttons are drawn: no, yes, ×. Empty: no question.
            "confirm_buttons": self.confirm_buttons(),
            // How many problems the last read of `settings.json` found.
            "settings_errors": self.model.settings_errors(),
            // A retired key or flag it names: flagged on the Settings pane's header, no toast. Null: none.
            "settings_warning": self.model.settings_warning(),
            // The editor on a draft (⌃G): what it edits, never the text. Null: none is open.
            "editor": self.editor_snapshot(),
            // Each hosted window's real frame, in the same global coordinates as `parking`.
            "hosted": hosted,
            // Each hosted pane's title-bar crop in points (0: none).
            "crop": crop,
            "terminals": terminals,
            // Each page whose renderer ended (`web::PageStop`): its pane, why, Reload offered.
            "page_stops": self.page_stops(),
            // Test runs only: pages asking to load from this Mac or the local network, and panes with an answer kept.
            "local_access": std::env::var_os("OTTOSPACE_E2E").map(|_| self.local_json()),
            // Test runs only: where the buttons of permission cards are, which no sneak label says.
            "permission_buttons": std::env::var_os("OTTOSPACE_E2E").map(|_| self.controls.permissions()),
            // Each file viewer as drawn: `body` (`markdown` with its blocks' `shape`, `lines`, `image`,
            // or null), never the file's text. Its path, kind, line and count are `state.viewers`.
            "viewers": self.viewers_snapshot(),
            // The user's `config.ts`: whether it is on, and how many commands it registered.
            "config_ts": self.config_ts_json(),
            // A test run's: the language hover, and the repositories whose server runs.
            "language": self.language_json(),
            // Each explorer's shape (rows, selected, open folders), never a name; a test run's adds its paths.
            "explorers": self.explorers_snapshot(),
            // Each review list's shape (rows by kind and counts, selected, ticks), never a path; a test run's adds its paths.
            "reviews": self.reviews_snapshot(),
            // A test run's stand-in clipboard: the last text copied. Null outside a test run.
            "copied": self.clipboard.test_text(),
            // The picker's rows as drawn, or null: `state.picker.items` narrowed by its filter,
            // then, once something is typed, the installed apps that are not running (`closed`).
            "picker_rows": self.model.picker.as_ref().map(Picker::matches),
            // The command palette's rows as drawn, or null: each `command`, `name`, `group` and `key`.
            "palette_rows": self.palette_rows(cx),
            "goto_rows": self.goto_rows(),
            // Test runs only: the clone dialog (its rows, the destination line, what it says) and the clone on its way.
            "clone": std::env::var_os("OTTOSPACE_E2E").map(|_| self.clone_json()),
            "cookie_import": std::env::var_os("OTTOSPACE_E2E").map(|_| self.cookie_import_json()),
            "profile_rules": std::env::var_os("OTTOSPACE_E2E").map(|_| self.profile_rules_json()),
            "speech_compare": std::env::var_os("OTTOSPACE_E2E").map(|_| self.speech_compare_json()),
            // The text field that has the keyboard (the new-task box's line or the picker's
            // filter), or null: its text, cursor and selection.
            "field": self.field_snapshot(),
            // Tasks as the Tasks section lists them, and how many need the user.
            "inbox": self.inbox(),
            "needs_you": self.model.needs_you(),
            // True once what the tags of the line in the new-task box may name has been read:
            // they are read on another thread, a moment after the line changes.
            "compose_read": self.model.compose_read(),
            // Where the new-task box is: `drawer`, or null while it is closed.
            "compose_host": self.model.compose.as_ref().map(|_| "drawer"),
            // The user's box is drawn centred over the dimmed panes, not in the drawer.
            "compose_centred": self.model.compose_centred(),
            "compose_placed": self.model.compose_placed(),
            // The box's line is a new routine's (the Routines section's +).
            "compose_routine": self.model.compose_routine,
            "compose_agent": self.model.compose_agent,
            "compose_applet": self.model.compose_applet,
            // The quick note box's pills (⌘⇧N), by kind: `meeting`, `transcript`, `front`; null while
            // it is closed. A meeting's title is drawn, never here.
            "quick_pills": self.model.quick_pills().map(|pills| pills.iter().map(|pill| pill.kind()).collect::<Vec<_>>()),
            // What ↵ in the box would do (`agent`, `starts`, `dir`, `branch`), or null.
            "compose_plan": self.model.compose_plan(),
            // What the box's pickers show (`project`, `place`, `agent`, `default`), or null without
            // them; and the open picker's list (`mark`, `rows`, `selected`), or null.
            "compose_choices": self.model.compose_choices().map(|mut choices| {
                choices.project = self.model.project_told(choices.project);
                choices
            }),
            "compose_picker": self.model.picker_told(),
            // The quick note's project (⌘⇧N): the line's `#project`, else that of what was in front
            // as it opened, or the one its picker took; null untagged or closed.
            "quick_project": self.model.project_told(self.model.quick_project()),
            // The one line under the box: what ↵ does with the line as it is, then the other keys;
            // null while it is closed. The tag hint, while the box's tags' sheet shows ("?", ⌘/).
            "compose_status": self.model.compose_status_told(),
            // Images pasted in the new-task box: how many, never their names.
            "compose_images": self.model.compose_images().len(),
            "compose_hint": self.model.compose_hint(),
            // Where the open box's ↵ starts its task (`space`, `name`), and whether that is not the
            // space on show (`elsewhere`); null while it is closed.
            "compose_target": self.model.compose.as_ref().and_then(|_| self.model.compose_space()).map(|of| serde_json::json!({
                "space": of,
                // Null where ↵ makes a new workspace (Home, a session's space, a new worktree or workspace).
                "name": self.model.compose_joined().map(|_| self.model.space_title(&of)),
                "elsewhere": self.model.compose_elsewhere(),
                // Where its Switch is drawn, while it is.
                "switch": self.controls.bounds("compose-switch").map(rect).filter(|_| self.model.compose_elsewhere()),
            })),
            // Nothing is open yet: the drawer shows the new task by itself.
            "welcome": self.model.welcome(),
            // The dropdown that finishes the tag at the cursor, or null: its `mark`, what is
            // `typed`, the `rows` (name, kind, detail, matched letters) and the one `selected`.
            "compose_menu": self.model.dropdown_told(),
            // Where that dropdown was drawn, or null without one.
            "compose_menu_bounds": self.model.dropdown().map(|_| rect(self.field.borrow().menu)),
            // Where each tag's cap in the box's tags' sheet was drawn, by its key (`#`, `>`, `p1`), or
            // null with the box closed; empty while the sheet is put away. A click on one types its mark.
            "compose_tags": self.model.compose.as_ref().map(|_| {
                let at = |key: &str| self.controls.bounds(&format!("compose:tag:{key}")).map(|b| (key.to_string(), rect(b)));
                ottospace_core::model::TAG_KEYS.iter().filter_map(|(key, _)| at(key)).collect::<BTreeMap<_, _>>()
            }),
            // The folder taken from a path's dropdown that the task's agent will run in, as the
            // line has it (`~/notes/`), or null.
            "compose_folder": self.model.compose_folder(),
            // What the box says it could not do ("no room in the line for that name"), or null.
            "compose_note": self.model.compose_note(),
            // The tab or pane an ⌥-click would reference, outlined while ⌥ is held over it
            // with the box open: its rect, or null.
            "compose_pointing": self.pointing.filter(|_| self.model.compose.is_some()).map(rect),
            // The Tasks section as drawn: each heading with its count and rows (none while it is
            // collapsed). `empty`: no task is listed, so the section shows how to file one.
            // `undo`: the move the line at its top offers to take back ("Dismissed"), while it shows.
            "tasks_bar": self.tasks_bar(),
            // The Project view, the Today footer and each listed task's hover card.
            "tasks_progress": progress::snapshot(self),
            // Sessions that are no task's, as the Tasks section draws them below the tasks:
            // derived facts only (runner, id, repository name, active, station and label, age).
            "sessions_bar": self.sessions_bar(),
            // The Repos section: each repository's name with where its heading was laid out
            // (`header`), and its checkouts (`rows`: `path`, `branch`, `default`, `label`, `row`).
            "repos_bar": self.repos_bar(),
            // The Projects section (`projects`): `on` while there is a notes folder, and each row in
            // its order: `placed`, `file`, `note`, `modified`, `used` and where it was drawn. Never a
            // project's title or path: those are the user's.
            "projects_bar": self.projects_bar(),
            // The Routines section (`routines`): `on` while there is a routines folder, and each row
            // in its order: `kind`, `next_fire`, `bypass` and where it was drawn. Never a name or file.
            "routines_bar": self.routines_bar(),
            // The Factories section (`factories`): `on` with the flag, and each row's counts of stations and
            // problems, whether it is a repository's `own`, and where it was drawn. Never a name or path.
            "factories_bar": self.factories_bar(),
            // The Apps section (`applets`): `on` with the flag, whether each row is `broken`, and the
            // panes whose app said it drew (`ready`). Never a name.
            "apps_bar": self.apps_bar(),
            "machines": self.machines_state(),
            // The History section (`history`): `on` while sessions are read, and each row's runner,
            // `last_activity`, `titled` and rect. Never a title, model or path.
            "history_bar": self.history_bar(),
            "history_usage": self.history_usage(),
            "agents_bar": self.agents_bar(),
            // The Changes section (`changes`): `checkout` while the workspace has one Repos
            // lists, `pr`, the branch's read, and each row's area, status, `read` and rect. Never a path.
            "changes_bar": self.changes_bar(),
            // The week's focus: the week, and of the areas set only how many and who set them.
            // Their names: the `week_focus` request.
            "week_focus": self.focus_state(),
            // The home screen, or null while the tab on show has a pane: each task's node (its
            // lane, depth and crossing of the lattice) and the rows under "Needs you".
            "home": self.model.home(&self.home.borrow().keep_out()),
            // What the home screen drew, in window points: its `area`, the `panel` (the new-task
            // line with its list) and each node's click target by task id. Also how often
            // lattice lines were built and painted, here and in empty panes.
            "home_drawn": self.home.borrow().snapshot(),
            // A test run only: the code city drawn in a task's empty tab (`code_city`): counts, the
            // picture's size in pixels, where it and the lit buildings are, why there is none
            // (`failed`). Never a file's name.
            "city": std::env::var_os("OTTOSPACE_E2E").map(|_| self.city_snapshot()),
            // A test run only: the developer's timed typing (`typing_time`): running, and the last
            // run's times by stage (ms).
            "typing": std::env::var_os("OTTOSPACE_E2E").map(|_| self.typing_snapshot()),
            // The Apps list: what can be hosted now. `icon`: its icon was read.
            "apps": self.apps.iter().map(|app| serde_json::json!({
                "name": app.name, "windows": app.windows, "icon": self.icons.contains_key(&app.name),
            })).collect::<Vec<_>>(),
            "ax_overlay": self.ax_overlay.as_ref().filter(|_| self.model.ax_overlay),
            // The accessibility inspector, or null: its pane, `counts` (nodes, pressable,
            // settable, each role's count), `rows` (depth, role, flags; no text), `selected`, `outline`.
            "inspector": self.inspector_snapshot(),
            // Sneak mode's labels, each with its control's id and frame, and the letters typed; or null.
            "sneak": self.model.sneak,
            // Test runs only: `live`, how often a pane went live; `frame_reads`, how often the
            // layout sync read a hosted window's frame over accessibility.
            "counts": std::env::var_os("OTTOSPACE_E2E").map(|_| serde_json::json!({
                "live": self.went_live,
                // Pull requests the user's click opened (a test run opens none).
                "pr_opens": self.pr_opens,
                // Terminal links the user's ⌘-click opened (a test run opens none).
                "link_opens": self.link_opens,
                "report_opens": self.report_opens,
                // Pages the user's title menu opened in the browser (a test run opens none).
                "browser_opens": self.browser_opens,
                // Frames a copy's or paste's pulse asked for: none once it is over.
                "clip_frames": self.clip_frames,
                // Double-clicks on the title bar that would zoom the window (a `mouse` request zooms none).
                "bar_zooms": self.bar_zooms,
                // "File…" choices: the open panel a test run does not show.
                "file_prompts": self.file_prompts,
                // Local folder… choices: the folder picker a test run does not show.
                "folder_picks": self.folder_picks,
                "web_menus": web::MENUS.load(std::sync::atomic::Ordering::Relaxed),
                "web_file_picks": web::FILE_PICKS.load(std::sync::atomic::Ordering::Relaxed),
                // Windows the picker's second step asked to host (a test run hosts none).
                "window_picks": self.window_picks,
                // "New window" asks by recipe: `open` with arguments, `tell` an Apple Event, its
                // "New Window" menu item (a test run asks no app).
                "new_windows_open": self.new_window_asks[0],
                "new_windows_tell": self.new_window_asks[1],
                "new_windows_menu_item": self.new_window_asks[2],
                // File lists the code city read: none at rest.
                "city_reads": self.city_reads(),
                // Frames the hovered beam's fade in the code city asked for: none under Reduce Motion.
                "city_beam_frames": self.city_beam_frames(),
                // Frames a place's first picture (its grid, else its city) fading in asked for: none at rest or under Reduce Motion.
                "city_fade_frames": self.city_fade_frames(),
                // Frames a city's first picture rising painted: none at rest or under Reduce Motion.
                "city_rise_frames": self.city_rise_frames(),
                // Rises started: one per folder a place shows, none under Reduce Motion.
                "city_rises": self.city_rises(),
                // Frames an agent's icon in the code city asked for as it glided: none at rest or under Reduce Motion.
                "city_agent_frames": self.city_agent_frames(),
                // The marks Core Animation moves over the code cities now, with no frame of ours: none under Reduce Motion.
                "city_motions": self.city_motions(),
                // Frames a read's flash, a search's sweep or its result's light in the code city asked for: none once they end, none under Reduce Motion.
                "city_glimmer_frames": self.city_glimmer_frames(),
                // Frames a city's camera asked for easing back after a reset: none at rest, none under Reduce Motion.
                "city_frames": self.city_frames.get(),
                // Glides a new task's city pane started (`Effect::CityGlide`): none under Reduce Motion.
                "city_glides": self.city_glides.get(),
                // Buildings lit once for an answer given in a city (`Effect::CityGlow`): none under Reduce Motion.
                "city_glows": self.city_card.glows,
                // Frames a working line's sweep asked for: none at rest, none under Reduce Motion.
                "shimmer_frames": self.sweep.frames.get(),
                // Frames a waiting dot's breath asked for (not the page's, which draws its own): none once none waits, none under Reduce Motion.
                "breath_frames": self.breath.frames.get(),
                // Frames an animated picture in a viewer moved on to: none paused, off show or under Reduce Motion.
                "picture_frames": self.picture_frames,
                // Frames the editor's caret glide and eased scrolls asked for: none at rest, none under Reduce Motion.
                "editor_frames": self.editor_frames.get(),
                // Frames the toast asked for as it came or went: none under Reduce Motion.
                "toast_frames": self.toast.frames,
                "toast_bar_frames": self.toast.bar_frames(),
                // Frames drawn while the calendar band's loading bar slides: none once a read lands.
                "band_frames": self.timeline.band_frames.get(),
                // Frames that drew the Calendar section's day: none at rest, its now line moves on the minute.
                "calendar_frames": self.timeline.day_frames.get(),
                // The frames the seal of a Done asked for, and those with its confetti: none under Reduce Motion.
                "seal_frames": self.seals.frames,
                // Frames the centred new-task box's grow or fade asked for: none at rest or under Reduce Motion.
                "fly_frames": self.fly.frames,
                "task_fill_frames": self.fly.fill_frames,
                // Frames a side overlay's slide in or back asked for: none under Reduce Motion.
                "overlay_frames": self.slides.frames,
                // Frames the zoom out or back in asked for (`zoom_out`): none at rest, none under Reduce Motion.
                "zoom_frames": self.zooming.frames,
                "seal_confetti_frames": self.seals.confetti_frames,
                // Frames the ghost cursors asked for as they glided: none at rest, none under Reduce Motion.
                "ghost_frames": self.ghosts.frames.get(),
                // Commits that pulsed a checkout's dot, and the frames the pulses asked for: none
                // at rest, none under Reduce Motion.
                "repo_pulses": self.model.head_pulses(),
                "repo_pulse_frames": self.repo_pulse_frames.get(),
                // Frames a working space's mark on the top row asked for: none while none works,
                // none under Reduce Motion.
                "space_pulse_frames": self.space_pulse_frames.get(),
                // How often GPUI's own handlers were kicked to draw again (`stall`): after a change
                // of the displays, or frames that stopped.
                "redraws": self.redraws,
                // ⌘⌘ double taps heard (`modifier_flags`).
                "double_cmds": self.double_cmds,
                "page_reopens": self.page_reopens,
                // Stay awake's holds asked for (`awake`): a test run holds no assertion.
                "awake_holds": self.awake_holds,
                // Tasks whose files are behind the state (`task_store`).
                "task_saves": self.task_store.behind(),
                "auth_asks": self.curtain.asks,
                "curtain_fronts": self.curtain.fronts,
                "curtain_frames": self.curtain.frames,
                "curtain_steps": self.curtain.steps.get(),
                // Test runs only: the times a drop would have moved ottospace's window.
                "main_moves": self.side_rail.main_moves,
                "main_fronts": self.side_rail.main_fronts,
                "surges": self.side_rail.surges,
                // Runs of the tick (`cadence`): each frame just after a change, else few at rest.
                "ticks": self.ticks,
                "frame_reads": self.hosted.values().map(|h| h.frame_reads).sum::<u64>(),
                // Scrolls over an app pane's picture, the entries they made, and the scrolls passed on to an app.
                "wheels": self.wheel.over,
                "wheel_entries": self.wheel.entries,
                "wheels_passed": self.wheel.passed,
                // Terminal cells drawn as shapes (box drawing, blocks), not font glyphs.
                "cell_art": terminal::art_cells(),
            })),
            // Test runs only: each press in an app a sneak label asked for, `[pane, path]`; else null.
            "app_presses": std::env::var_os("OTTOSPACE_E2E").map(|_| &self.sneak_reads.presses),
            // The bindings the user knows (`key_use`), by id. Null outside a test run: what the
            // user's keys are used for is never on the socket.
            "keys_known": std::env::var_os("OTTOSPACE_E2E").map(|_| self.keys_known()),
            // Test runs only: the transcript drawer's rows (`from`, `final`, `text`; a pause as
            // `paused_ms`), and where its controls were drawn, by id. Null outside a test run:
            // what was heard never reaches a client.
            "listen_lines": self.listen_lines(),
            "listen_rects": self.listen_rects(),
            // Where dictation's mic, strip, ring and status line were drawn; never the words.
            // Null outside a test run.
            "dictate_rects": self.dictate_rects(),
            // Where the open box's controls were drawn, by id (`compose-attach`, `compose-sheet`).
            // Null outside a test run.
            "compose_rects": std::env::var_os("OTTOSPACE_E2E").filter(|_| self.model.compose.is_some()).map(|_| {
                let ids = [
                    "compose-attach",
                    "compose-sheet",
                    "compose-edge",
                    "compose-tags",
                    "compose-start",
                    "compose-there",
                    "compose-now",
                    "compose-call",
                    "picker:=",
                    "picker:#",
                    "picker:>",
                    "picker:%",
                    "picker:@",
                    "picker:!",
                    "picker:?",
                    "picker:~",
                    "picker:&",
                    "picker:…",
                    "compose-comment",
                    // Its notice's, while nothing draws it.
                    "page-reload:box",
                    "chromium-relaunch",
                    "attached-off:0",
                    "attached-off:1",
                    "attached-off:2",
                    "place-tab:new",
                    "place-tab:existing",
                ];
                let ids = ids.into_iter().map(str::to_string);
                let mut drawn = ids.filter_map(|id| Some((id.clone(), rect(self.controls.bounds(&id)?)))).collect::<BTreeMap<_, _>>();
                // The open picker's list.
                if self.model.picker_menu().is_some() {
                    drawn.insert("picker-list".into(), rect(self.field.borrow().menu));
                }
                drawn
            }),
            // Test runs only: the Curtain's windows a run would open (it opens none), one per
            // display in screen order: its frame, whether it shows the prompt, blurred behind or not.
            // Test runs only: the presentation options the Curtain's guard would set (bits of
            // `NSApplicationPresentationOptions`) and its covers' window level. Null while it is down.
            "curtain_guard": std::env::var_os("OTTOSPACE_E2E").map(|_| self.curtain_guard_state()),
            // Test runs only: what the Curtain draws besides the counts and prompt: its first-use
            // `note`, the `low_battery` line, its words' `drift` from the middle. Null while it is down.
            "curtain_drawn": std::env::var_os("OTTOSPACE_E2E").map(|_| self.curtain_drawn_state()),
            // Test runs only: the main window's alpha, just under 1 while what it covers draws on.
            "window_opacity": std::env::var_os("OTTOSPACE_E2E").and_then(|_| {
                // SAFETY: GPUI's own view, on the main thread.
                ns_view(window).and_then(|view| unsafe { ottospace_mac::window::alpha(view) })
            }),
            "curtain_face": std::env::var_os("OTTOSPACE_E2E").map(|_| self.curtain_face_state()),
            "curtain_covers": std::env::var_os("OTTOSPACE_E2E").map(|_| {
                let blur = curtain::blurred();
                let covers = self.model.curtain_covers().into_iter();
                covers.map(|c| serde_json::json!({"frame": curtain::rect(c.frame), "prompt": c.prompt, "blur": blur})).collect::<Vec<_>>()
            }),
            // Test runs only: Ask's panel while open: its line, whether it waits for the
            // dispatcher, its proposal, and the keys it takes. Null outside a test run.
            "ask_bar": std::env::var_os("OTTOSPACE_E2E").and_then(|_| {
                let bar = self.model.ask_bar()?;
                let keys = self.model.ask_keys();
                let keys = serde_json::json!({"escape": keys.escape, "enter": keys.enter, "send": keys.send, "dismiss": keys.dismiss, "hold": keys.hold});
                use ottospace_core::model::ask_bar::Step;
                // The card's step, never its words: `secs` while asking, `here` for a local match.
                let step = match self.model.ask_step() {
                    Some(Step::Listening) => serde_json::json!({"name": "listening"}),
                    Some(Step::Asking { secs, .. }) => serde_json::json!({"name": "asking", "secs": secs}),
                    Some(Step::Proposal { .. }) => serde_json::json!({"name": "proposal"}),
                    Some(Step::Outcome { here, .. }) => serde_json::json!({"name": "outcome", "here": here}),
                    None => serde_json::Value::Null,
                };
                Some(serde_json::json!({"said": bar.said, "waiting": bar.waiting(), "proposal": bar.proposal, "keys": keys, "step": step, "life": self.model.ask_life()}))
            }),
            // Test runs only: where Ask's card is drawn. Null outside a test run.
            "ask_rects": self.ask_rects(),
            // Test runs only: a waiting agent's card in a city (`city_card_state`). Null outside a test run.
            "city_card": std::env::var_os("OTTOSPACE_E2E").and_then(|_| self.city_card_state()),
            // Test runs only: the side rail: its display's place, side, out, pinned. Null outside one.
            "side_rail": std::env::var_os("OTTOSPACE_E2E").and_then(|_| self.model.side_rail()),
            // Test runs only: the top row's Code button (`on`, `here`, its counts). Null outside one, or with none.
            "code_button": self.code_button_state(),
            // Test runs only: the change read on the side rail's display. Null outside one.
            "rail_review": self.rail_review_state(),
            // Test runs only: what a copy or paste lights while its notice shows (`Clip::lights`;
            // the pulse is its first `PULSE_MS`): the cells, by (row, first column, last column),
            // and whether the pane's border. Null outside a test run.
            "clip_lights": std::env::var_os("OTTOSPACE_E2E").and_then(|_| {
                let (lit, _) = self.model.clip.as_ref().and_then(|clip| self.clip_lights(clip.pane?))?;
                Some(serde_json::json!({"cells": lit.cells, "ring": lit.ring}))
            }),
            // Test runs only: where an offer chip's words (`words:<pane>`), their tooltip (`tip`,
            // while it shows) and a listed offer's picture (`thumb:<window>`) were drawn. Never the
            // words. Null outside a test run.
            "offer_rects": std::env::var_os("OTTOSPACE_E2E").map(|_| {
                let named = |(mark, bounds): (&Mark, &Bounds<Pixels>)| match mark {
                    Mark::OfferWords(pane) => Some((format!("words:{pane}"), rect(*bounds))),
                    Mark::OfferTip => Some(("tip".to_string(), rect(*bounds))),
                    Mark::OfferThumb(id) => Some((format!("thumb:{id}"), rect(*bounds))),
                    _ => None,
                };
                marks.iter().filter_map(named).collect::<BTreeMap<_, _>>()
            }),
            // Test runs only: each pane's ghost cursor drawn this frame: its tip,
            // its act's target, where it is bound, its mark, how much of it shows, its task's number and
            // whether a status is said. Null outside a test run.
            "act_rects": std::env::var_os("OTTOSPACE_E2E").map(|_| {
                let drawn = self.ghosts.drawn.borrow();
                drawn.iter().map(|(pane, ghost)| (pane.to_string(), ghost.clone())).collect::<BTreeMap<_, _>>()
            }),
            // Test runs only: the same of each desktop window's cursor, by the window's id, in the points of what
            // draws it: its panel, or this window in a run that shows no real one.
            "window_act_rects": std::env::var_os("OTTOSPACE_E2E").map(|_| self.ghosts.windows_drawn()),
            // Test runs only: where each app pane's accessibility icon was drawn, by pane. Null
            // outside a test run.
            "ax_mode_rects": std::env::var_os("OTTOSPACE_E2E").map(|_| {
                let drawn = |pane: &PaneId| Some((pane.to_string(), rect(self.controls.bounds(&format!("ax-mode:{pane}"))?)));
                self.model.ax_mode.facts.keys().filter_map(drawn).collect::<BTreeMap<_, _>>()
            }),
            // While the key reference shows, in a test run: its groups' binding ids in order, the
            // known ones and whether they are open, and where `Known · n` is drawn. Else null.
            "key_reference": std::env::var_os("OTTOSPACE_E2E").filter(|_| self.model.keys).map(|_| {
                let reference = self.key_reference(cx).0;
                key_use::snapshot(&reference, marks.get(&Mark::KeysKnown).copied().map(rect))
            }),
            // The workbooks by name: `id`, `name`, `open` (on the top row) and `task` (bound to). No directory.
            "workbooks": self.workbooks_json(),
            "workbooks_closing": self.closing_json(),
            // What the toast offers to take back (`closed`), or null.
            "workbook_offer": self.model.workbooks.offered(),
            // A row's open menu (its …), or null: `workbook` (whose item on the top row), `selected`
            // (the item the keys are on), `items` (each `item`, `label`, `key` and `rect`).
            "row_menu": self.row_menu_json(),
            // Each scroll area whose content does not fit, by its id (`tasks`, `repos`, `apps`,
            // `picker`, `keys`, `terminal:<pane>`): its bar's `track` and `thumb` in
            // window points, and the bar's `opacity` (0 once it has faded).
            "scrollbars": self.bars.snapshot(),
            // Test runs only: each scroll area laid out (not a terminal), also one that fits, and which of its edges
            // fade (`top`, `bottom`; the tab row's `left`, `right`). Null outside a test run.
            "overflow": std::env::var_os("OTTOSPACE_E2E").map(|_| {
                let (mut all, mut rail) = (self.bars.overflow(), self.side_rail.apps_bars.overflow());
                if let (Some(all), Some(rail)) = (all.as_object_mut(), rail.as_object_mut()) {
                    all.append(rail);
                }
                all
            }),
            // Test runs only: the parts of the title bar AppKit moves the window by. Null outside a test run.
            "drag_region": std::env::var_os("OTTOSPACE_E2E")
                // SAFETY: GPUI's own view, on the main thread.
                .and_then(|_| ns_view(window).and_then(|view| unsafe { ottospace_mac::window::drag_region(view) })),
            // The capture key, and what was drawn of the draft or the brief.
            "capture": self.capture_snapshot(),
            // The bug button (`icon`), the report being made (`report`: its marks with their
            // comments, what has the keyboard), the rects blanked, and the picture's size in pixels.
            "bug": self.bug_snapshot(),
            // The right drawer: where its conversation is drawn (`body`), each task's agent
            // (`model`, `ended`, its terminal's `lines`), the workspace ⌘↵ goes to, and why no
            // agent runs for the task on show (`note`).
            "drawer": self.talk_snapshot(),
            // The top row's spaces, hidden ones too: whose (`of`), `hidden`, `selected`, and
            // `tabs` as places; and each live task's badge letters.
            "spaces": self.model.space_rows(),
            "badges": self.model.badges().into_iter().filter_map(|(subject, mono)| Some((subject.task()?.to_string(), serde_json::Value::from(mono)))).collect::<serde_json::Map<String, serde_json::Value>>(),
            // The meeting timeline: counts, times and stages only, never a title or a place.
            "calendar": self.calendar_snapshot(),
            // The status bar's segments: the place (`text`, `rect`), whether a meeting shows (its
            // `rect` and its Join's, never its title), the agents (`text`, `rect`), and how many
            // steps they were shortened (`shrink`, 0 to 8).
            "status_bar": self.status_snapshot(),
            // Test runs only: the theme in use, and the ground everything is drawn on.
            "theme": std::env::var_os("OTTOSPACE_E2E").is_some().then(|| serde_json::json!({
                "name": self.model.theme_name(),
                "background": format!("{:06x}", look::hex(theme::BACKGROUND)),
            })),
            // Frames drawn (`number`), actions dispatched (`seq`) and how many of them the last
            // frame drew (`drawn`); `waited_ms`: how long a test run's reply waited for that frame.
            // `window`: the window's number, for `screencapture -l`.
            "frame": {
                "number": self.renders, "seq": self.seq, "drawn": self.drawn_seq, "waited_ms": 0,
                "window": ns_view(window).map(|view| unsafe { ottospace_mac::window::number(view) }),
            },
        });
        // Restored or rebuilt panes still empty: `pane`, `why`, and where its "Open <App>" is drawn, or null.
        state["unfilled"] = unfilled.into();
        // Test runs only: what each app pane's stream has sent, `stream_samples_<pane>` (`counts`
        // holds numbers only); the pixel size of the frame it holds and the scale it captures at;
        // the scale of ottospace's display and of the parked windows' display.
        if let Some(counts) = state["counts"].as_object_mut() {
            for (id, hosted) in &self.hosted {
                counts.insert(format!("stream_samples_{id}"), hosted.latest.samples.load(Relaxed).into());
                let held = hosted.frame().map_or((0, 0), |f| (f.get_width(), f.get_height()));
                counts.insert(format!("stream_width_{id}"), held.0.into());
                counts.insert(format!("stream_height_{id}"), held.1.into());
                counts.insert(format!("stream_scale_{id}"), hosted.shown_scale.into());
            }
            counts.insert("scale".into(), (window.scale_factor() as f64).into());
            counts.insert("parking_scale".into(), display::parking_scale(window.scale_factor() as f64).into());
            // Accessibility mode writes asked for, on and off (`ax_mode`).
            let writes = |on: bool| self.ax_modes.writes.iter().filter(|(_, was)| *was == on).count();
            counts.insert("ax_mode_ons".into(), writes(true).into());
            counts.insert("ax_mode_offs".into(), writes(false).into());
        }
        // Where the box offers a choice of where the task works: `new` (a new worktree, the user's
        // choice), the repository's name and the `branch` it would make; else null.
        state["compose_worktree"] = serde_json::json!(self.model.compose_worktree());
        state
    }

    /// The hosted window behind `pane`, if it is an app pane.
    fn ax_source(&self, pane: Option<PaneId>) -> Option<ax_debug::Hosted> {
        let id = pane?;
        let h = self.hosted.get(&id)?;
        Some(ax_debug::Hosted::new(id, h.pid, h.window_id, h.crop, h.bounds.get()))
    }

    /// Toggles the accessibility overlay, or with `refresh` shows it; either way a shown overlay
    /// reads the focused app pane's tree again, off the UI thread.
    fn toggle_ax_overlay(&mut self, refresh: bool, window: &Window, cx: &mut Context<Self>) -> Result<(), String> {
        let source = self.ax_source(self.model.focused);
        let showing = self.model.ax_overlay;
        if (refresh || !showing) && source.is_none() {
            return Err("the accessibility overlay needs a focused app pane".into());
        }
        if !(refresh && showing) {
            self.dispatch(Action::ToggleAxOverlay, self.input, window, cx);
        }
        if let Some(source) = source.filter(|_| self.model.ax_overlay) {
            cx.spawn(async move |this, cx| {
                let overlay = cx.background_executor().spawn(async move { ax_debug::Overlay::load(source) }).await;
                let _ = this.update(cx, |this, cx| {
                    // A slow read may land after focus moved; keep only the focused pane's.
                    if this.model.focused != Some(overlay.pane) {
                        return;
                    }
                    this.ax_overlay = Some(overlay);
                    cx.notify();
                });
            })
            .detach();
        }
        Ok(())
    }

    /// Adds an app pane for an already-captured window. `None`: the core opened no pane for it,
    /// and the window is back where it was.
    fn attach(
        &mut self,
        mut hosted: Hosted,
        action: Action,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<PaneId> {
        let pid = hosted.pid;
        if !self.known.iter().any(|(p, _)| *p == pid) {
            // Its dialogs open now too: only those that open later are judged (`adopt_new_windows`).
            let ids = ax::Window::all_of(pid).iter().filter(|w| w.judged()).filter_map(ax::Window::id).collect();
            self.known.push((pid, ids));
        }
        let effects = self.dispatch(action, self.input, window, cx);
        // The pane opened last: a settle may ask for more after it (`Effect::WatchSlots`).
        let opened = effects.iter().rev().find(|effect| matches!(effect, Effect::Opened(_)));
        if let Some(Effect::Opened(id)) = opened {
            // A pane in a background tab is not drawn, so the layout sync never parks its
            // window. Move it off screen now; it is sized when its tab is first shown.
            let drawn = self.model.drawn_panes().contains(id);
            hosted.ax_moves = self.ax_modes.moves.get(&pid).copied();
            if !drawn {
                let spot = display::parking_spot(window.scale_factor() as f64);
                hosted.ax_moving(hosted.ax_moves, false);
                let _ = hosted.window.set_position(spot);
                hosted.ax_moving(hosted.ax_moves, true);
            }
            if hosted.off_screen {
                self.broke(format!("{}'s window was off screen: it goes back to the middle of the screen", hosted.app));
            }
            trace::record("host", serde_json::json!({ "pane": id, "window": hosted.window_id }));
            self.cells.insert(*id, hosted.bounds.clone());
            self.hosted.insert(*id, hosted);
            self.ax_facts(*id, pid, window, cx);
            return Some(*id);
        }
        trace::record("host_refused", serde_json::json!({ "window": hosted.window_id }));
        hosted.release();
        None
    }

    /// Hosts the app's window (`Which`) in a pane: of `task`'s workspace, if its agent asked. The error
    /// also shows in the Apps list.
    fn open_app(
        &mut self,
        app: (&str, Which),
        axis: Axis,
        new_tab: bool,
        task: Option<TaskId>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // Cleared first: a notice hosting sets (a window found off screen) outlives a success.
        self.error = None;
        let result = self.try_open_app(app, axis, new_tab, task, window, cx);
        if let Err(err) = &result {
            self.error = Some(err.clone());
        }
        cx.notify();
        result
    }

    fn try_open_app(
        &mut self,
        app: (&str, Which),
        axis: Axis,
        new_tab: bool,
        task: Option<TaskId>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.hosting {
            return Err("window hosting is off in e2e runs".into());
        }
        let (name, which) = app;
        let target = self.app_target(name, which, task)?;
        // An app another agent of the task's call has, any window of it, while they work apart: refused.
        self.app_apart(target.window.pid(), task)?;
        // Already in a pane: go to it (and its tab) instead of doing nothing.
        if let Some((pane, _)) = self.hosted.iter().find(|(_, h)| h.window_id == target.id) {
            let pane = *pane;
            // A task's agent finds it in `workspace`: the user stays where they are.
            if task.is_none() {
                self.dispatch(Action::Focus { pane }, self.follow_up(), window, cx);
            }
            return Ok(());
        }
        if let Some(task) = task {
            self.model.pane_open_check(task)?;
            // In front, the user may be typing in it: hosted, it would vanish, then `follow_front_app`
            // would take them to its pane.
            if ax::is_frontmost(target.window.pid()) {
                return Err(format!("{name} is in front, the user may be in it: try again later"));
            }
        }
        let hosted = Hosted::new(target)?;
        if let Some(task) = task {
            let action = Action::AppHost { task, kind: hosted.kind(), axis };
            let opened = self.attach(hosted, action, window, cx);
            return opened.map(drop).ok_or_else(|| format!("{name}: no pane opened: your task's workspace is gone"));
        }
        self.host_in_new_pane(hosted, axis, new_tab, window, cx);
        Ok(())
    }

    /// A captured window in a new pane along `axis`, or a new tab first. `None`: no pane opened.
    fn host_in_new_pane(
        &mut self,
        hosted: Hosted,
        axis: Axis,
        new_tab: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<PaneId> {
        // The window is in hand, so the tab will not be left empty.
        if new_tab {
            self.dispatch(Action::NewTab, self.input, window, cx);
        }
        let action = Action::Open { kind: hosted.kind(), axis, beside: None };
        self.attach(hosted, action, window, cx)
    }

    /// Starts an app that is not running, in the background: its window is wanted in a pane, not
    /// in front of ottospace. By the path it was found at, so nothing but that app can start.
    /// `wanted`: the window a rebuilt pane asked for, which waits in line even if the app is on its way.
    fn launch(
        &mut self,
        app: Installed,
        axis: Axis,
        new_tab: bool,
        wanted: Option<host_window::Wanted>,
    ) -> Result<(), String> {
        let on_its_way = self.launching.iter().any(|launch| launch.app.path == app.path);
        if on_its_way && wanted.is_none() {
            return Ok(());
        }
        // Running, with no window to host (minimised, on another Space): `open` would only
        // bring it to the front. A rebuilt pane still asks: it waits for the window it wants.
        if wanted.is_none() && apps::running_bundles().contains(&app.path) {
            return Err(format!("{} is running but has no window on this Space", app.name));
        }
        if !on_its_way {
            match std::process::Command::new("open").arg("-g").arg(&app.path).status() {
                Ok(status) if status.success() => {}
                Ok(_) => return Err(format!("{} could not be opened", app.name)),
                Err(err) => return Err(format!("{} could not be opened: {err}", app.name)),
            }
        }
        let origin = self.input;
        self.launching.push(Launch { app, axis, new_tab, since: Instant::now(), origin, wanted, windows: None });
        Ok(())
    }

    /// Hosts the window of each app started from the list, once it has one. A started app is
    /// known by its bundle, not its name: `Visual Studio Code` runs as `Code`. It gives up after
    /// a while: some apps open a sign-in window, or none.
    fn host_launched(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.launching.is_empty() {
            return;
        }
        // First: an app that now runs leaves the "not running" list, so a window that is not
        // ready yet is tried again here, not started a second time by `open_app`.
        self.refresh_apps();
        let running = self.apps.clone();
        for mut launch in std::mem::take(&mut self.launching) {
            let bundle = Some(PathBuf::from(&launch.app.path));
            let app = running.iter().find(|app| icon::bundle_of(app.pid) == bundle);
            // An app that brings its own windows back opens them one by one: a rebuilt pane's window is
            // picked by title only once their number has stopped changing.
            let settled = app.is_some_and(|app| {
                let count = ax::Window::standard_of(app.pid).len();
                let since =
                    launch.windows.filter(|(before, _)| *before == count).map_or_else(Instant::now, |(_, at)| at);
                launch.windows = Some((count, since));
                ottospace_core::records::settled(count, since.elapsed().as_millis() as u64)
            });
            // Listed, but its main window may not be ready yet: try again until the time is up.
            self.launched_later = true;
            let hosted = app.is_some_and(|app| match &launch.wanted {
                // As whoever asked: a client's window is no place of the user's (`not_placed`).
                Some(wanted) => {
                    settled
                        && self
                            .with_origin(launch.origin, |this| this.host_window_of(app.pid, wanted, window, cx))
                            .is_ok()
                }
                None => self.with_origin(launch.origin, |this| {
                    this.open_app((&app.name, Which::Process(app.pid)), launch.axis, launch.new_tab, None, window, cx)
                        .is_ok()
                }),
            });
            self.launched_later = false;
            if hosted {
                continue;
            }
            let late = launch.since.elapsed() > LAUNCH_WAIT;
            let seconds = LAUNCH_WAIT.as_secs();
            let why = late.then(|| format!("{} did not open a window in {seconds} seconds", launch.app.name));
            // A rebuilt tab's pane that waited for it says so.
            if let Some((pane, why)) = launch.wanted.as_ref().map(|wanted| wanted.into).zip(why.clone()) {
                self.model.update(Action::Unfilled { pane, why }.sent_by(Origin::System));
            }
            // A try that was too early is not a failure yet. Said as the launch's sender: a
            // client's wait neither clears nor covers what the user's step said.
            self.with_origin(launch.origin, |this| this.error.clone_from(&why));
            if !late {
                self.launching.push(launch);
            }
        }
        cx.notify();
    }

    /// A hosted app came to the front by itself (a click on its Dock icon, ⌘Tab) showing a
    /// window ottospace holds. That window is parked off screen, so the user would see nothing
    /// happen: go to its pane and give it the keyboard.
    ///
    /// It acts when the app comes forward or shows another window, not for as long as it is in
    /// front: the user may be in a window of that app that ottospace does not hold, and must be
    /// left there. A move that cannot be made yet (a box is open) is kept and made when it can.
    fn follow_front_app(&mut self, window: &Window, cx: &mut Context<Self>) {
        // One question an app, not a pane. An app that is in front is asked which window it shows.
        let mut pids: Vec<i32> = self.hosted.values().map(|hosted| hosted.pid).collect();
        pids.sort_unstable();
        pids.dedup();
        let front = pids.into_iter().find(|pid| ax::is_frontmost(*pid)).map(|pid| (pid, ax::Window::main_id(pid)));
        if front != self.front_hosted {
            self.front_hosted = front;
            // The pane of the window it shows, if ottospace holds that window. No stand-in: a
            // window ottospace does not hold, or may not hold, is the user's business.
            let shown = front.and_then(|(_, window)| window);
            self.wanted = self.hosted.iter().find(|(_, h)| Some(h.window_id) == shown).map(|(id, _)| *id);
            // An app in front within a second of its pane leaving live (a click, a key, the return
            // key): its own late activation from going live, not the user's choice.
            let left = self.left_live.filter(|(_, at)| at.elapsed() < Duration::from_secs(1));
            // Its keys would go to its parked window: ottospace takes them back.
            let late = left.is_some_and(|(pid, _)| front.is_some_and(|(front, _)| front == pid));
            if late && self.model.live.is_none() {
                self.wanted = None;
                cx.activate(true);
            }
        }
        let Some(pane) = self.wanted else { return };
        // Already the one on screen.
        if self.model.live == Some(pane) {
            self.wanted = None;
            return;
        }
        // The core would drop the move behind a box or in visual mode. Wait: do not come
        // forward either, which would only take the app away from the user. Sneak mode waits
        // too: the core keeps the keyboard under the labels.
        if self.model.keys
            || self.model.quick_look.is_some()
            || matches!(
                self.model.mode(),
                Mode::Pick | Mode::Palette | Mode::Compose | Mode::Visual | Mode::Sneak | Mode::Confirm
            )
            || self.model.mode() == Mode::Inline
        {
            return;
        }
        self.wanted = None;
        // ottospace must be on screen under the window it is about to place. In front, but not
        // the front app: activating ottospace here would race the app's own activation and
        // could win, leaving the keys with ottospace while the status bar says APP.
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::AppKit(appkit) = handle.as_raw()
        {
            unsafe { ottospace_mac::window::order_front(appkit.ns_view.as_ptr()) };
        }
        self.dispatch(Action::Enter { pane }, Origin::System, window, cx);
        cx.notify();
    }

    /// Removes panes whose window is gone (closed by the user or the app).
    fn drop_closed(&mut self, window: &Window, cx: &mut Context<Self>) {
        // An unreadable frame alone is no proof: a busy app times the call out, and its parked
        // window would be stranded. The window server says whether the window is still there.
        let gone = |h: &Hosted| h.window.frame().is_none() && !recovery::window_exists(h.window_id);
        let gone: Vec<PaneId> = self.hosted.iter().filter(|(_, h)| gone(h)).map(|(id, _)| *id).collect();
        // An app that remakes its window closes the old one, then opens the new: while it runs, a
        // gone window is reported after `REMADE_MS`, so its new one is seen and offered first.
        let now = now_ms();
        self.gone_since.retain(|id, _| gone.contains(id));
        let gone: Vec<PaneId> = gone
            .into_iter()
            .filter(|id| {
                let running = self.hosted.get(id).is_some_and(|h| ax::app_identity(h.pid).1.is_some());
                let since = *self.gone_since.entry(*id).or_insert(now);
                !running || now.saturating_sub(since) >= REMADE_MS
            })
            .collect();
        // Each window's id as its app gives it now: Zoom moves its meeting window's id between its
        // windows, and the slot its pane becomes waits for the id it had last. Kept on no answer.
        for hosted in self.hosted.values_mut() {
            if let Some(id) = hosted.window.quick(ax::Window::identifier_read) {
                hosted.seen.identifier = id;
            }
        }
        for id in gone {
            self.gone_since.remove(&id);
            eprintln!("pane {id}: window gone");
            // Nothing to put back, so stop the stream here instead of `release` in `dispatch`.
            let (mut app_running, mut was) = (false, None);
            if let Some(hosted) = self.hosted.remove(&id) {
                was = Some(hosted.seen.clone());
                app_running = ax::app_identity(hosted.pid).1.is_some();
                trace::record("window_gone", serde_json::json!({ "pane": id, "window": hosted.window_id }));
                let _ = hosted.stream.stop_capture();
                give_back::forget(hosted.window_id);
                // Its app may still be frontmost with no window here: take the keyboard back.
                if self.model.live == Some(id) && ax::is_frontmost(hosted.pid) {
                    cx.activate(true);
                }
            }
            // A slot waits for it, and so do the user's pane and one offering a window its app remade.
            let gone = Action::WindowGone { pane: id, app_running, at: now_ms(), was };
            self.dispatch(gone, Origin::System, window, cx);
        }
    }

    /// Judges windows that appeared since we started watching their app (e.g. a second browser
    /// window), each by its app's newest pane (`rules::decide`): none splits it by itself (only a
    /// `split` rule). It stays a free window over that pane, and a standard one is offered there.
    /// Each window is judged once, when first seen as standard or a dialog, and logged.
    fn adopt_new_windows(&mut self, window: &Window, cx: &mut Context<Self>) {
        let mut fresh = Vec::new();
        for (pid, seen) in &mut self.known {
            // "New window" hosts the window it asked for (`host_new_window`).
            if self.asked.as_ref().is_some_and(|asked| asked.of(*pid)) {
                continue;
            }
            for window in ax::Window::all_of(*pid) {
                // A toast or popover is looked at again next time: it may become a window.
                if let Some(id) = window.id()
                    && !seen.contains(&id)
                    && window.quick(ax::Window::judged)
                {
                    seen.insert(id);
                    fresh.push((id, window));
                }
            }
        }
        let drawn = self.model.drawn_panes();
        // The id read when it was first seen: read again later it may fail, and it is never seen again.
        for (id, ax_window) in fresh {
            let pid = ax_window.pid();
            let beside = self.hosted.iter().filter(|(_, h)| h.pid == pid).map(|(id, _)| *id).max();
            // The pane it would split, if drawn: a background tab's bounds are stale.
            let pane = beside.filter(|id| drawn.contains(id)).and_then(|id| self.hosted.get(&id));
            let pane = pane.map(|h| (h.bounds.get(), h.min_width)).filter(|(b, _)| f32::from(b.size.width) >= 1.0);
            // A short wait for each read: a hung app costs a blink, not seconds.
            let (frame, modal, sheet) = ax_window.quick(|w| (w.frame(), w.modal(), w.sheet()));
            let shape = rules::Shape {
                modal,
                sheet,
                size: frame.map(|f| [f.size.width, f.size.height]),
                pane: pane.map(|(b, _)| to_cg(b.size)).map(|s| [s.width, s.height]),
                min_width: pane.and_then(|(_, min)| min),
                alone: beside.is_none(),
            };
            let (decided, bundle, subrole, title, identifier) = ax_window.quick(|w| window_decide(w, &shape));
            let logged = pop_ups::Seen { bundle: bundle.as_deref(), subrole: &subrole };
            // An offer's line says what the core made of it: a slot's, or the chip's.
            let offers = decided.place == (rules::Place::Float { offer: true }) && beside.is_some();
            if !offers {
                pop_ups::log(&logged, &shape, &decided, None);
            }
            match decided.place {
                rules::Place::Split => {
                    if let Ok(hosted) = capture::target(ax_window).and_then(Hosted::new) {
                        let action = Action::Adopt { kind: hosted.kind(), beside, seen: None };
                        self.attach(hosted, action, window, cx);
                    }
                }
                // Only while its app has a pane: an app given back is left alone.
                rules::Place::Float { offer } if let Some(pane_id) = beside => {
                    let geo = self.pane_geo(window, cx).0;
                    let pane = pane.map(|(b, _)| recovery::to_frame(geo.on_screen(b)));
                    let screens = recovery::screens();
                    // Parked: no pane of its app is up and the app is not in front, so ottospace is.
                    let up = |id: &PaneId| self.model.live == Some(*id);
                    let parked = !self.hosted.iter().any(|(id, h)| h.pid == pid && up(id)) && !ax::is_active(pid);
                    let ottospace = Some(recovery::to_frame(own_frame(window, cx)));
                    let spots = &screens.spots;
                    let sight =
                        rules::Sight { screens: &screens.visible, main: screens.main, ottospace, parked, spots };
                    let to = frame.and_then(|f| rules::float_to(recovery::to_frame(f), pane, &sight));
                    let moved = to.is_some_and(|(x, y)| ax_window.set_position(CGPoint::new(x, y)).is_ok());
                    ax_window.raise_only();
                    trace::record("float", serde_json::json!({ "window": id, "moved": moved }));
                    if offer {
                        let frame = frame.map(recovery::to_frame).unwrap_or_default();
                        let subrole = subrole.clone();
                        let sheet = shape.sheet;
                        let seen =
                            ottospace_core::slot::Seen { pid, window: id, title, identifier, subrole, frame, sheet };
                        self.offer_window(pane_id, seen, (&logged, &shape, &decided), window, cx);
                    }
                }
                rules::Place::Float { .. } | rules::Place::Leave => {}
            }
        }
    }

    /// Parks panes whose size changed, and keeps the live window glued to its pane: re-places it
    /// when the pane moves, and every ~500ms (`check`) if the app or user moved it away. A check
    /// also reads each window's size, for an app that resized it by itself.
    /// On a `check`, returns each settled pane's content size, whole size and window size.
    fn sync_layout(&mut self, window: &Window, cx: &App, check: bool) -> Vec<(PaneId, [f32; 2], [f32; 2], [f32; 2])> {
        let mut measured = Vec::new();
        // Only panes of the tabs on show are drawn; a background pane's bounds are stale.
        let drawn = self.model.drawn_panes();
        let scale = window.scale_factor() as f64;
        // Only on a check, with windows hosted: it asks each display's mode, and this runs every frame.
        let spot = (check && !self.hosted.is_empty()).then(|| display::parking_spot(scale));
        let live = self.model.live;
        // The windows follow their panes as laid out in this frame, each in the window drawing it.
        let geos: HashMap<PaneId, (Geo, Option<ottospace_core::ax::Frame>)> =
            self.hosted.keys().map(|id| (*id, self.pane_geo(window, cx))).collect();
        // While a divider is dragged, no window is resized: once more on release (`divider_released`), not each frame.
        let dragging = self.divider_held(cx).is_some();
        for (id, hosted) in &mut self.hosted {
            let Some((geo, keep)) = geos.get(id) else { continue };
            let (keep, rect) = (*keep, geo.on_screen(hosted.bounds.get()));
            if rect.size.width < 1.0 {
                continue; // not laid out yet
            }
            let crop = hosted.crop_at(rect, geo.top_limit());
            let rect = pane_rect(rect, keep, live == Some(*id), crop);
            if live == Some(*id) && !dragging {
                let drifted = check && hosted.window_frame().is_some_and(|f| f.origin != raised(rect, crop).origin);
                if hosted.placed != rect || drifted {
                    hosted.place(rect, crop);
                }
            // Also when the spot moved: displays changed, or ottospace is on one of another scale.
            } else if !dragging
                && (hosted.parked_size != rect.size
                    || hosted.crop != crop
                    || spot.is_some_and(|spot| hosted.parked_at != spot))
            {
                hosted.park(rect.size, scale, crop);
            }
            // Only on a check: reading a window's size is a synchronous accessibility call.
            // An app that resized its own window: the preview and the click rule follow it.
            // The window was asked for the pane's size: what it has now is what it kept.
            // Not during a divider's drag: the window was not asked for the pane's size yet.
            if check
                && !dragging
                && let Some(kept) = hosted.show(scale)
                && let Some(frame) = self.frames.get(id)
                && drawn.contains(id)
            {
                hosted.min_width = rules::refused_width(hosted.min_width, kept.width, rect.size.width);
                let content = [rect.size.width as f32, rect.size.height as f32];
                // The pane's size with its 1pt border.
                let outer = frame.get().size;
                let outer = [f32::from(outer.width) + 2.0, f32::from(outer.height) + 2.0];
                measured.push((*id, content, outer, [kept.width as f32, kept.height as f32]));
            }
        }
        measured
    }

    /// Fits each terminal's grid to its pane, redraws on new output, closes panes whose shell exited.
    /// A program that asked (DECSET 1004) hears when its terminal gets or loses the focus: the
    /// pane's keyboard, its tab, ottospace's windows (`Model::focus_terminal`). A test run's
    /// windows are never the active ones: they count as active.
    fn tell_focus(&mut self, cx: &App) {
        let active = cx.active_window().is_some() || std::env::var_os("OTTOSPACE_E2E").is_some();
        let now = self.model.focus_terminal(active);
        let was = std::mem::replace(&mut self.focus_told, now);
        if was != now {
            if let Some(terminal) = was.and_then(|id| self.terminals.get(&id)) {
                terminal.focus(false);
            }
            if let Some(terminal) = now.and_then(|id| self.terminals.get(&id)) {
                terminal.focus(true);
            }
        }
    }

    fn sync_terminals(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (mut redraw, mut exited, mut asks) = (false, Vec::new(), Vec::new());
        let mut early = false;
        for (id, terminal) in &mut self.terminals {
            if let Some(bounds) = self.cells.get(id) {
                terminal.fit(bounds.get().size, self.cell);
            }
            if terminal.take_shown() {
                redraw = true;
                early |= Self::take_echo(&mut self.echo_draw, *id);
            }
            if let Some(text) = terminal.take_copy_ask() {
                asks.push((*id, text));
            }
            if terminal.exited() {
                exited.push(*id);
            }
        }
        // A program asked to set the clipboard: the core holds it for the user (`copy_ask`), timed
        // by the loop's clock, which no clock change moves.
        let mut waiting = false;
        for (pane, text) in asks {
            self.dispatch(Action::CopyAsked { pane, text, now: loop_ms() }, Origin::System, window, cx);
            waiting |= self.model.copy_asks.get(&pane).is_some_and(|ask| !ask.too_large);
        }
        // Its Copy wakes once the guard has passed: drawn again then.
        if waiting {
            cx.spawn(async move |this, cx| {
                let guard = ottospace_core::copy_ask::GUARD_MS + 20;
                cx.background_executor().timer(Duration::from_millis(guard)).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        for id in exited {
            trace::record("terminal_exit", serde_json::json!({ "pane": id }));
            self.dispatch(Action::Close { pane: Some(id) }, Origin::System, window, cx);
        }
        if redraw {
            self.output = true;
            cx.notify();
            if early {
                window.defer(cx, |window, cx| window.draw_after_input(cx));
            }
        }
    }

    fn take_echo(pending: &mut Option<(PaneId, Instant)>, pane: PaneId) -> bool {
        pending.take_if(|(id, _)| *id == pane).is_some_and(|(_, at)| at.elapsed() < Duration::from_millis(50))
    }

    /// New output of a terminal on show (a pane's, the drawer agent's, the editor's): a frame asked
    /// for; a hidden tab's draws nothing. Not while one is asked for already: that frame reads every
    /// grid as it is then.
    fn take_output(&mut self, cx: &mut Context<Self>) -> bool {
        if self.output {
            self.terminals.values().for_each(Terminal::frame_asked);
            // Another pane can already have asked for this frame.
            return self.echo_draw.is_some_and(|(id, _)| {
                self.terminals.get(&id).is_some_and(Terminal::take_shown) && Self::take_echo(&mut self.echo_draw, id)
            });
        }
        let mut echo = false;
        let panes = self.terminals.iter().map(|(id, t)| {
            let dirty = t.take_shown();
            if dirty {
                echo |= Self::take_echo(&mut self.echo_draw, *id);
            }
            dirty
        });
        let drawer = self.drawer.agents.values().map(|a| a.terminal.take_shown());
        // Every one taken (no short cut): each is drawn by the one frame.
        if panes.chain(drawer).fold(false, |any, dirty| any | dirty) {
            self.output = true;
            cx.notify();
        }
        echo
    }

    /// A ⌘ shortcut reached GPUI: kept with the mode and focus it met, logged when taken. Plain
    /// keys are never logged: they are what the user types; nor a held key's repeats.
    fn key_arrived(&mut self, key: &Keystroke) {
        if key.modifiers.platform && !ottospace_mac::window::key_repeating() {
            // A client may name any key (`cmd-/a/path`): only a key's own name is logged.
            let named = key.key.chars().count() == 1
                || (key.key.len() <= 9 && key.key.chars().all(|c| c.is_ascii_alphanumeric()));
            let keys = if named { key.unparse() } else { Keystroke { key: "other".into(), ..key.clone() }.unparse() };
            let (mode, focus, by) = (self.model.mode(), self.model.focus_target(), format!("{:?}", self.input));
            self.key_pending = Some(serde_json::json!({ "keys": keys, "mode": mode, "focus": focus, "by": by }));
        }
    }

    /// The kept shortcut's line, `taken` by: a binding's action, `confirm`, `handler` or `none`.
    fn key_taken(&mut self, taken: &str) {
        if let Some(mut fields) = self.key_pending.take() {
            fields["taken"] = taken.into();
            event_log::event("key", fields);
        }
    }

    /// Keys go to the focused terminal. ⌘ shortcuts do not encode, so they fall through to bindings.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        // Still held after it ended sneak mode (a wrong letter, say): not typed into the terminal.
        if self.sneak_spent && event.is_held {
            cx.stop_propagation();
            return;
        }
        self.sneak_spent = false;
        // So for the ↵ or Esc that left the overview (`zoom_out`).
        if self.zoom_spent && event.is_held {
            cx.stop_propagation();
            return;
        }
        self.zoom_spent = false;
        // So for the key that closed a row's menu.
        if self.row_menu_spent && event.is_held {
            cx.stop_propagation();
            return;
        }
        self.row_menu_spent = false;
        // The pairing code's field, while the Machines section shows it.
        let plain = !(key.modifiers.platform || key.modifiers.control || key.modifiers.alt);
        let paste = key.modifiers.platform && !key.modifiers.control && !key.modifiers.alt && key.key == "v";
        let pair_key = if paste { Some("paste") } else { plain.then_some(key.key.as_str()) };
        if let Some(pair_key) = pair_key
            && self.pair_code_key(pair_key, key.key_char.as_deref(), window, cx)
        {
            return cx.stop_propagation();
        }
        // While dictating, Esc drops the words and goes no further; hands-free, ↵ keeps them, and
        // never reaches the box or the shell under them.
        // A ↵ or Esc the card took, held: its repeats reach nothing (a red one's second ↵, then the
        // shell; what Ask went back to).
        if self.dictate_card_spent && event.is_held {
            return cx.stop_propagation();
        }
        self.dictate_card_spent = false;
        // Ask's panel first: its Esc and ↵ while it has something to answer; one held reaches nothing. A ↵
        // held since before it was the card's stays its pane's.
        let held = event.is_held && key.key == "enter";
        if !held && key.modifiers == Modifiers::default() && self.ask_key(&key.key, window, cx) {
            self.dictate_card_spent = true;
            return cx.stop_propagation();
        }
        // A ↵ that does nothing there goes nowhere: the next one may still be the card's.
        if key.key != "enter" || key.modifiers != Modifiers::default() || !self.model.enter_idle() {
            self.ask_elsewhere(self.input, window, cx);
        }
        // The command card over the terminal with the keyboard takes ↵ and Esc; another key drops it.
        if self.dictate_card_key(&key.key, key.modifiers == Modifiers::default(), window, cx) {
            self.dictate_card_spent = key.key == "enter";
            return cx.stop_propagation();
        }
        if key.key == "escape" && self.dictate_escape(window, cx) {
            return cx.stop_propagation();
        }
        if key.key == "enter" && key.modifiers == Modifiers::default() && self.dictate_enter(window, cx) {
            return cx.stop_propagation();
        }
        // A bug report covers the window: it takes every key but ⌘ shortcuts.
        if self.model.bug.is_some() {
            return self.bug_key(event, window, cx);
        }
        // Quick Look takes the keyboard: Esc closes, ← → step, ↵ opens it in a pane; other plain
        // keys reach nothing behind it. ⌘ shortcuts go to their bindings (pane actions wait); sneak
        // mode's letters go to its labels.
        if self.model.quick_look.is_some() && self.model.sneak.is_none() {
            let plain = !(key.modifiers.platform || key.modifiers.control || key.modifiers.alt);
            let action = match key.key.as_str() {
                "escape" => Some(Action::QuickLookClose),
                "left" if plain => Some(Action::QuickLookStep { delta: -1 }),
                "right" if plain => Some(Action::QuickLookStep { delta: 1 }),
                "enter" if plain => Some(Action::QuickLookPane),
                _ => None,
            };
            if let Some(action) = action {
                self.dispatch(action, self.input, window, cx);
            }
            // Only ⌘ shortcuts pass: a ⌃C (or ⌘K's clear) never reaches the terminal under the picture.
            let clear = ottospace_core::terminal::clear_key(&key.key, crate::mods(key.modifiers));
            if !key.modifiers.platform || key.key == "escape" || clear {
                cx.stop_propagation();
                return;
            }
        }
        // The key reference takes the keyboard: Esc closes it, and no other key reaches the
        // terminal or the picker behind it. (⌘ shortcuts go to their bindings; the core ignores
        // pane actions while it is open, and ⌘/ closes it.)
        if self.model.keys {
            let plain = !(key.modifiers.platform || key.modifiers.control || key.modifiers.alt);
            if key.key == "escape" {
                self.dispatch(Action::CloseKeys, self.input, window, cx);
            } else if key.key == "enter" && plain {
                self.dispatch(Action::KeysKnown, self.input, window, cx);
            } else if let Some(step) = key_step(&key.key, key.modifiers.shift).filter(|_| plain) {
                // The list is longer than a small window: these keys scroll it.
                self.bars.step("keys", step);
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        // A row's open menu takes the user's plain keys: its own, and any other closes it.
        let plain = !(key.modifiers.platform || key.modifiers.control || key.modifiers.alt);
        // The week's focus editor: its keys; other plain keys wait. ⌘ shortcuts go to their bindings.
        if !key.modifiers.platform && self.model.sneak.is_none() && self.week_focus_key(&key.key, window, cx) {
            return cx.stop_propagation();
        }
        // The slot dialog: ↵ keeps, Esc closes, its letters choose, its title words type (⌥ and ⌃ edit
        // them); other keys wait. ⌘ shortcuts go to their bindings.
        if !key.modifiers.platform && self.model.sneak.is_none() {
            match self.slot_dialog_key(event, window, cx) {
                Some(true) => return cx.stop_propagation(),
                // Text: the input method types it into the title words.
                Some(false) => return,
                None => {}
            }
        }
        if plain && self.model.sneak.is_none() && self.agent_menu_key(&key.key, window, cx) {
            cx.stop_propagation();
            return;
        }
        if plain && self.model.sneak.is_none() && self.row_menu_key(&key.key, window, cx) {
            cx.stop_propagation();
            return;
        }
        // Esc during a pane drag cancels it, and a `mouse` request's button is up again.
        // Not a client's Esc over the user's reorder: only the user puts it back.
        let users_reorder = self.model.reorder().is_some() && self.input != Origin::User;
        if key.key == "escape" && cx.has_active_drag() && !users_reorder {
            self.reorder_cancel(window, cx);
            self.held = false;
            cx.stop_active_drag(window);
            cx.notify();
            cx.stop_propagation();
            return;
        }
        // ⌘⇧⌥1..9 move the focused pane to a tab of the selected space, as ⌘1..9 count them. GPUI
        // gives no physical key, so the shifted characters are trusted on a US layout only.
        let m = key.modifiers;
        let us_layout = matches!(cx.keyboard_layout().id(), "com.apple.keylayout.US" | "com.apple.keylayout.ABC");
        let place = keys::move_to_tab_key(&key.key, m.shift, us_layout);
        if let Some(place) = place.filter(|_| m.platform && m.alt && !m.control) {
            self.key_used(Binding::MoveToTab);
            if let Some(tab) = self.model.visible_tab(place) {
                self.dispatch(Action::MovePane { pane: None, tab }, self.input, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        let digit = key.key.parse::<usize>().ok().filter(|d| (1..=9).contains(d));
        // ⌘⌃1..⌘⌃9 selected a space of the top row, ⌘⌥1..⌘⌥9 went to a mark; they do nothing now (⌘P switches).
        if digit.is_some() && m.platform && m.control != m.alt && !m.shift {
            cx.stop_propagation();
            return;
        }
        // ⌘1..⌘9 select a tab of the selected space.
        if key.modifiers.platform
            && let Some(digit) = key.key.parse::<usize>().ok().filter(|d| (1..=9).contains(d))
        {
            self.key_used(Binding::TabNumber);
            self.dispatch(Action::PaneTabAt { index: digit - 1 }, self.input, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.model.sneak.is_some() {
            self.sneak_key(event, window, cx);
            return;
        }
        // A comment typed in the editor: its keys are the editor's, below.
        if self.model.inline_input.is_some() && !self.model.editor_keys() {
            self.inline_key(event, window, cx);
            return;
        }
        // Zoomed out: its keys, and nothing typed into the tab under it.
        if self.model.zoom.is_some() {
            self.zoom_key(event, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.model.picker.is_some() {
            self.picker_key(event, window, cx);
            return;
        }
        if self.model.palette.is_some() {
            self.palette_key(event, window, cx);
            return;
        }
        if self.model.clone.is_some() {
            self.clone_key(event, window, cx);
            return;
        }
        if self.model.profile_rules.is_some() {
            self.profile_rules_key(event, window, cx);
            return;
        }
        if self.model.speech_compare.is_some() {
            self.speech_compare_key(event, window, cx);
            return;
        }
        if self.model.cookie_import.is_some() {
            self.cookie_import_key(event, window, cx);
            return;
        }
        if self.model.mode() == Mode::Inspect {
            self.inspector_key(event, window, cx);
            return;
        }
        // The editor on a message has the keyboard: a key it does not take reaches nothing under it.
        if self.model.editor_keys() {
            if self.viewer_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.model.compose_keys() {
            self.compose_key(event, window, cx);
            return;
        }
        if self.model.mode() == Mode::Annotate {
            self.annotate_key(event, window, cx);
            return;
        }
        if self.model.mode() == Mode::Visual {
            self.visual_key(event, window, cx);
            return;
        }
        if self.model.mode() == Mode::List {
            self.list_key(event, window, cx);
            return;
        }
        if self.model.mode() == Mode::Card {
            return self.city_card_press(event, window, cx);
        }
        if self.model.mode() == Mode::Talk {
            return self.talk_key(event, window, cx);
        }
        if self.model.mode() == Mode::Code {
            return self.code_here_key(event, window, cx);
        }
        // A watched session's transcript, selected: Esc clears it, never the focused terminal's.
        if self.chat_page_key(&key.key, crate::mods(key.modifiers)) {
            return cx.stop_propagation();
        }
        if self.model.keyboard_explorer().is_some() && self.explorer_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.model.keyboard_review().is_some() && self.review_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        // The code view's files and its diff have their keys from its own window; in a test run there is but this one.
        if ask_panel::test_run()
            && (self.rail_rows_key(&event.keystroke, event.is_held, window, cx)
                || self.rail_escape_key(&event.keystroke, event.is_held, window, cx))
        {
            return cx.stop_propagation();
        }
        let elsewhere =
            !ask_panel::test_run() && self.model.keyboard_viewer() == Some(ottospace_core::model::rail_review::RAIL);
        let keyed = self.model.keyboard_viewer().is_some()
            || viewer::key_name(event).is_some_and(|key| self.model.city_takes(&key));
        if keyed && !elsewhere && self.viewer_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        // ↵ on a focused pane that waits for a window its app remade: Bring it here.
        if key.key == "enter"
            && !key.modifiers.modified()
            && let Some(id) = self.model.offer_enter()
        {
            self.offer_send(Action::OfferAccept { window: id, axis: Axis::Right }, window, cx);
            cx.stop_propagation();
            return;
        }
        // ↵ on a focused slot that offers a window: Bring it here (the core says which).
        if key.key == "enter"
            && !key.modifiers.modified()
            && let Some(pane) = self.model.enter_accepts()
        {
            self.offer_send(Action::SlotAccept { pane }, window, cx);
            cx.stop_propagation();
            return;
        }
        // A web pane with the keyboard: the user's key to its page. ⌘ shortcuts stay ottospace's.
        // A client's key never reaches a page: a task acts on one only by agent mode's acts.
        if let Some(id) = self.model.keyboard_web()
            && self.input == Origin::User
            && !key.modifiers.platform
            && self.web.key(id, key, event.is_held)
        {
            return cx.stop_propagation();
        }
        let Some(terminal) = self.model.focused.and_then(|id| self.terminals.get(&id)) else {
            // Esc that nothing else takes (no mode, no terminal to type it in) dismisses the notice.
            if key.key == "escape" && !key.modifiers.modified() && self.dismiss_notice(window, cx) {
                cx.stop_propagation();
            }
            return;
        };
        let key = &event.keystroke;
        let m = key.modifiers;
        let mods = crate::mods(m);
        if clears_selection(&key.key, mods, terminal.has_selection()) {
            terminal.clear_selection();
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if self.input == Origin::User
            && !m.platform
            && !m.control
            && key.key_char.as_ref().is_some_and(|text| text.chars().any(|c| !c.is_control()))
        {
            self.typing_log.borrow_mut().terminal.input(Instant::now());
        }
        if !m.platform && (key.key_char.is_some() || key.key == "backspace") && gpui::early_draw_enabled() {
            self.echo_draw = self.model.focused.map(|id| (id, Instant::now()));
        }
        terminal::send_key(terminal, event, cx);
    }

    /// The wheel or trackpad over a terminal pane.
    fn wheel(
        &mut self,
        id: PaneId,
        delta: ScrollDelta,
        at: Option<(gpui::Point<Pixels>, Modifiers)>,
        cx: &mut Context<Self>,
    ) {
        let height = self.cell.height;
        // Over a cell, for a program that reads the mouse. The socket's `scroll` names none: it
        // moves the history, as ⇧ and the wheel do.
        let history = Mods { shift: true, ..Mods::default() };
        let under = |(at, m)| Some((self.cell_under(id, at)?, crate::mods(m)));
        let (cell, mods) = at.and_then(under).unwrap_or((CellPoint::default(), history));
        let dy = terminal::wheel_dy(delta.pixel_delta(height), mods.shift);
        if let Some(terminal) = self.terminals.get_mut(&id) {
            terminal.wheel(dy, height.into(), cell, mods);
            cx.notify();
        }
    }

    /// A press on a terminal starts a selection there: a drag, or a word or line by click count;
    /// with ⇧ it moves the far end of the one there (`press`).
    /// It also focuses the pane (`click_pane`), so the first click on an unfocused pane selects too.
    /// A press, before the element under it acts: on the root, and on an open overlay (which
    /// occludes the root, so its capture never sees a press there).
    pub(crate) fn press_first(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Seen here, not by the title bar: some of its buttons stop the press. `hold_bar` sees the rest.
        if event.click_count == 1 {
            self.bar_held = self.on_bar_control(event.position);
        }
        if self.input == Origin::User {
            self.chat_page_unpress();
        }
        self.ask_elsewhere(self.input, window, cx);
        // A press outside a row's open menu closes it, and is no press on what is there.
        if self.row_menu_press(event, window, cx) || self.agent_menu_press(event, window, cx) {
            return cx.stop_propagation();
        }
        // ⌥-click while the new-task box is open references what is under it, and
        // does nothing else: the tab is not selected, the pane not focused.
        if self.compose_point(event, window, cx) {
            return cx.stop_propagation();
        }
        if self.model.visual.is_some() {
            self.dispatch(Action::LeaveVisual, self.input, window, cx);
        }
        // The same for sneak mode: the click is the choice.
        if self.model.sneak.is_some() {
            self.dispatch(Action::LeaveSneak, self.input, window, cx);
        }
        // And for a name being typed: a click elsewhere ends it.
        // Not a click in it: that places its cursor.
        if self.model.inline_input.is_some()
            && !self.in_inline_field(event.position)
            && !self.board_press(event.position)
            && !self.design_press(event.position, window, cx)
        {
            self.dispatch(Action::InlineLeave, self.input, window, cx);
        }
    }

    /// A web pane's header: ‹ › ↻ and its address, a field while the user types one (a click on
    /// it). The whole address shows here, never in the state.
    fn web_header(&self, id: PaneId, url: &str, profile: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        use ottospace_core::model::web::WebStep;
        let (back, forward) = self.web.history(id);
        let button = |name: &'static str, glyph: &'static str, step: WebStep, on: bool| {
            div()
                .id((name, id))
                .flex_none()
                .px_1()
                .text_color(rgb(if on { theme::TEXT } else { theme::MUTED }))
                .child(glyph)
                // The press focuses the pane, and does not reach the header: an unsteady click
                // would start a drag.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(Action::Focus { pane: id }, this.input, window, cx);
                    }),
                )
                .when(on, |d| {
                    d.cursor_pointer().hover(|s| s.text_color(rgb(theme::PRIMARY))).on_click(cx.listener(
                        move |this, _, window, cx| {
                            drop(this.dispatch(Action::WebStep { pane: id, step }, this.input, window, cx))
                        },
                    ))
                })
        };
        let buttons = [
            button("web-back", "‹", WebStep::Back, back),
            button("web-forward", "›", WebStep::Forward, forward),
            button("web-reload", "↻", WebStep::Reload, true),
        ];
        // Its profile (its own logins and cookies): a click lists them, and New Profile….
        let chip = div()
            .id(("web-profile", id))
            .flex_none()
            .px_1()
            .rounded_sm()
            .bg(rgb(theme::SELECTED))
            .text_color(rgb(theme::MUTED))
            .cursor_pointer()
            .hover(|s| s.text_color(rgb(theme::TEXT)))
            .child(profile.unwrap_or("default").to_string())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| this.web_profile_menu(id, window, cx)));
        // ↗: the page, or local file, in the default browser (the user's logins there), the pane kept.
        let out = !url.is_empty();
        let pop_out = div()
            .id(("web-pop-out", id))
            .flex_none()
            .px_1()
            .text_color(rgb(if out { theme::TEXT } else { theme::MUTED }))
            .child("↗")
            // As ‹ › ↻: the press focuses the pane and does not reach the header.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(Action::Focus { pane: id }, this.input, window, cx);
                }),
            )
            .when(out, |d| {
                d.cursor_pointer().hover(|s| s.text_color(rgb(theme::PRIMARY))).on_click(cx.listener(
                    move |this, _, window, cx| {
                        drop(this.dispatch(Action::WebPopOut { pane: id }, this.input, window, cx))
                    },
                ))
            });
        let typing = matches!(&self.model.inline_input, Some(InlineInput::Address { pane, .. }) if *pane == id);
        let address = match typing {
            true => div()
                .flex()
                .flex_1()
                .min_w_0()
                .text_color(rgb(theme::TEXT))
                .child(self.render_field("address", cx))
                .into_any_element(),
            false => div()
                .id(("address", id))
                .flex()
                .flex_1()
                .min_w_0()
                .cursor(CursorStyle::IBeam)
                .child(cut_text(url.to_string()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    drop(this.dispatch(Action::WebAddressEdit { pane: id }, this.input, window, cx))
                }))
                .into_any_element(),
        };
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .items_center()
            .children(buttons)
            .child(chip)
            .child(address)
            .child(pop_out)
            .into_any_element()
    }

    /// Web pane `id`'s profile menu (AppKit's): the default, each profile made, New Profile…
    /// (a name asked), Agent Permissions…. Shown after this update: AppKit's loops take the events meanwhile.
    fn web_profile_menu(&mut self, id: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        use ottospace_mac::context_menu::{Entry, ask_name, pop_up};
        // A test run shows none: AppKit's menu would take the keyboard and wait for a hand.
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            return;
        }
        let at = window.mouse_position();
        let current = match self.model.pane(id).map(|p| &p.kind) {
            Some(Kind::Web { profile, .. }) => profile.clone(),
            _ => return,
        };
        let names = self.web.profiles().into_iter().chain(current.clone()).collect::<std::collections::BTreeSet<_>>();
        let names: Vec<String> = names.into_iter().collect();
        const NEW: i32 = 100_000;
        const RULES: i32 = NEW + 1;
        let item =
            |id: i32, title: &str, checked: bool| Entry::Item { id, title: title.into(), enabled: true, checked };
        let mut entries = vec![item(0, "default", current.is_none())];
        entries
            .extend(names.iter().enumerate().map(|(i, name)| item(i as i32 + 1, name, current.as_ref() == Some(name))));
        entries.extend([Entry::Separator, item(NEW, "New Profile…", false), item(RULES, "Agent Permissions…", false)]);
        let by = self.input;
        cx.spawn_in(window, async move |this, cx| {
            // The window's view as it is now (it may have closed since the click).
            let Ok(Some(view)) = cx.update(|window, _| ns_view(window)) else { return };
            // SAFETY: the window's view, just read live; outside GPUI's updates.
            let chosen = unsafe { pop_up(view, f32::from(at.x).into(), f32::from(at.y).into(), &entries) };
            let profile = match chosen {
                None => return,
                Some(0) => None,
                // What agents may do in the profile it is in now.
                Some(RULES) => {
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.dispatch(Action::ProfileRulesOpen { pane: id }, by, window, cx);
                    });
                    return;
                }
                Some(NEW) => {
                    // Asked again, saying why, until a name it keeps or Cancel.
                    let mut info = "Its own logins and cookies, by name: letters, digits, - and _.";
                    loop {
                        let Some(typed) = ask_name("New Profile", info) else { return };
                        if let Some(name) = ottospace_core::model::web::profile_name(&typed) {
                            break Some(name);
                        }
                        info = "Not a name it keeps: letters, digits, - and _, at most 32, not \"default\".";
                    }
                }
                Some(at) => match names.get(at as usize - 1) {
                    Some(name) => Some(name.clone()),
                    None => return,
                },
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::WebProfile { pane: id, profile }, by, window, cx);
            });
        })
        .detach();
    }

    /// A web pane's page, its pointer and wheel handed to it (`web::Pointer`). A press still
    /// reaches the pane: it focuses it.
    fn web_body(&self, id: PaneId, url: &str, cx: &mut Context<Self>) -> AnyElement {
        use web::Pointer;
        // While a picture is annotated a click on another pane captures it: the page gets none.
        let send = move |this: &mut Self, at, pointer, modifiers| {
            // Only the user's hand: a client's click never reaches a page (agent mode's acts do).
            if this.model.annotated().is_none() && this.input == Origin::User {
                this.web.pointer(id, at, pointer, modifiers)
            }
        };
        // The pointer's shape the page asks for (a link's hand, a field's I-beam); not while a
        // click captures the pane.
        let cursor = if self.model.annotated().is_none() { self.web.cursor(id) } else { CursorStyle::Arrow };
        let mut body = div().id(("web", id)).size_full().cursor(cursor);
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            let release = move |this: &mut Self, e: &gpui::MouseUpEvent| {
                send(this, e.position, Pointer::Release { button: e.button, clicks: e.click_count }, e.modifiers)
            };
            body = body
                .on_mouse_down(
                    button,
                    cx.listener(move |this, e: &MouseDownEvent, _, _| {
                        send(this, e.position, Pointer::Press { button: e.button, clicks: e.click_count }, e.modifiers)
                    }),
                )
                .on_mouse_up(button, cx.listener(move |this, e, _, _| release(this, e)))
                // Let go over another pane: a drag the page started still ends.
                .on_mouse_up_out(button, cx.listener(move |this, e, _, _| release(this, e)));
        }
        body.on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, _| {
            send(this, e.position, Pointer::Move(e.pressed_button), e.modifiers)
        }))
        .on_scroll_wheel(cx.listener(move |this, e: &ScrollWheelEvent, _, _| {
            // Lines (a mouse's wheel) as a line of text each.
            let delta = e.delta.pixel_delta(px(16.));
            send(this, e.position, Pointer::Wheel { x: f32::from(delta.x), y: f32::from(delta.y) }, e.modifiers)
        }))
        .on_hover(cx.listener(move |this, hovered: &bool, window, _| {
            if !hovered {
                send(this, window.mouse_position(), Pointer::Leave, Modifiers::default())
            }
        }))
        // Files from Finder: the page's drop (an upload's drop zone).
        .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::SELECTED)))
        .on_drop(cx.listener(move |this, dropped: &gpui::ExternalPaths, window, _| {
            if this.model.annotated().is_none() {
                this.web.drop_files(id, Some(window.mouse_position()), dropped.paths())
            }
        }))
        .child(self.web.body(id, url))
        .into_any_element()
    }

    fn terminal_mouse_down(&mut self, id: PaneId, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) {
        // While a picture is annotated a click on another pane captures it: it selects nothing.
        if self.model.annotated().is_some() {
            return;
        }
        let Some(at) = self.cell_under(id, event.position) else { return };
        // ⌘-click on a link: a pane beside, if the core says so (the user's click, a web page).
        // ⌘⇧-click: the browser.
        if event.modifiers.platform
            && let Some(link) = self.terminals.get(&id).and_then(|terminal| terminal.link_at(at))
        {
            let browser = event.modifiers.shift;
            self.dispatch(Action::LinkOpen { url: link.url, pane: Some(id), browser }, self.input, window, cx);
            // A page's pane took focus (from a moved pane's window, it is about to): the pane's own click would take it back.
            if self.model.focused != Some(id) || self.side_rail_box_window(window) {
                cx.stop_propagation();
            }
            return;
        }
        // ⌘-click on a text file's path: the viewer beside, reused for the next one.
        if event.modifiers.platform && self.terminal_path_click(id, at, window, cx) {
            return;
        }
        // A program that reads the mouse gets the press, unless ⇧ or ⌥ is held: those select.
        if self.terminal_press(id, at, Button::Left, event.modifiers) {
            return cx.notify();
        }
        if let Some(terminal) = self.terminals.get(&id) {
            terminal.select_start(at, press(event.click_count, event.modifiers.shift));
            (self.dragging, self.drag_at) = (Some(id), None);
            cx.notify();
        }
    }

    /// A press for a program that reads the mouse, by the modes it has now: reported, and its
    /// button followed until it comes up. One button at a time; false if the program took none.
    fn terminal_press(&mut self, id: PaneId, at: CellPoint, button: Button, modifiers: Modifiers) -> bool {
        let mods = crate::mods(modifiers);
        let Some(terminal) = self.terminals.get(&id).filter(|_| self.reporting.is_none()) else { return false };
        let mode = terminal.mouse_mode();
        let taken = press_is_the_programs(mode, mods) && terminal.report(Pointer::Press(button), at, mods, mode);
        if taken {
            self.reporting = Some((id, button, at));
        }
        taken
    }

    /// The right or middle button on a terminal: a program that reads the mouse gets it.
    fn terminal_button(&mut self, id: PaneId, event: &MouseDownEvent, button: Button, cx: &mut Context<Self>) {
        if let Some(at) = self.cell_under(id, event.position)
            && self.terminal_press(id, at, button, event.modifiers)
        {
            cx.notify();
        }
    }

    /// The button a program got the press of comes up, anywhere (outside the window too): it hears
    /// the release. Another button's release is not it.
    fn terminal_release(&mut self, up: Button, position: Option<gpui::Point<Pixels>>, modifiers: Modifiers) {
        let Some((id, button, at)) = self.reporting.filter(|(_, button, _)| *button == up) else { return };
        self.reporting = None;
        let at = position.and_then(|p| self.cell_under(id, p)).unwrap_or(at);
        if let Some(terminal) = self.terminals.get(&id) {
            terminal.report(Pointer::Release(button), at, crate::mods(modifiers), terminal.mouse_mode());
        }
    }

    /// A move over a terminal whose program reads the mouse: reported once a cell, with the button
    /// held (1002) or without (1003), as the program asked.
    fn terminal_pointer_move(&mut self, event: &MouseMoveEvent, shown: &[PaneId]) {
        let mods = crate::mods(event.modifiers);
        if let Some((id, button, last)) = self.reporting {
            let Some(at) = self.cell_under(id, event.position).filter(|at| (at.row, at.col) != (last.row, last.col))
            else {
                return;
            };
            if let Some(terminal) = self.terminals.get(&id) {
                terminal.report(Pointer::Move(Some(button)), at, mods, terminal.mouse_mode());
            }
            self.reporting = Some((id, button, at));
            return;
        }
        if event.pressed_button.is_some() {
            return;
        }
        // Only a pane on show there: a hidden tab's keeps the bounds it was last drawn at.
        let under = |id: &&PaneId| self.cells.get(id).is_some_and(|c| c.get().contains(&event.position));
        let over = shown.iter().find(under).copied();
        let Some((id, at)) = over.and_then(|id| Some((id, self.cell_under(id, event.position)?))) else { return };
        if self.hovered.replace((id, at.row, at.col)) == Some((id, at.row, at.col)) {
            return;
        }
        if let Some(terminal) = self.terminals.get(&id) {
            terminal.report(Pointer::Move(None), at, mods, terminal.mouse_mode());
        }
    }

    /// With ⌘ held (`cmd`), the shown terminal cell at `position` if a link is on it: drawn underlined.
    fn link_hover_at(&mut self, position: gpui::Point<Pixels>, cmd: bool, shown: &[PaneId], cx: &mut Context<Self>) {
        let on = cmd.then_some(shown).and_then(|shown| {
            let under = |id: &&PaneId| self.cells.get(id).is_some_and(|c| c.get().contains(&position));
            shown.iter().find(under).and_then(|id| Some((*id, self.cell_under(*id, position)?)))
        });
        if self.link_hover != on {
            self.link_hover = on;
            cx.notify();
        }
    }

    /// A drag extends the selection, even past the pane's edge. Released anywhere, it ends. `shown`: the panes in
    /// the window it moved in.
    fn mouse_move(&mut self, event: &MouseMoveEvent, shown: &[PaneId], cx: &mut Context<Self>) {
        self.terminal_pointer_move(event, shown);
        self.link_hover_at(event.position, event.modifiers.platform && event.pressed_button.is_none(), shown, cx);
        let Some(id) = self.dragging else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.dragging = None;
            return;
        }
        self.drag_at = Some(event.position);
        if let (Some(at), Some(terminal)) = (self.cell_under(id, event.position), self.terminals.get(&id)) {
            terminal.select_to(at);
            cx.notify();
        }
    }

    /// While a selection drag is held past the grid's top or bottom, the terminal scrolls a
    /// little each step (`edge_scroll`), and the selection follows into the history.
    fn drag_scroll(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(at)) = (self.dragging, self.drag_at) else { return };
        let (Some(bounds), Some(terminal)) = (self.cells.get(&id).map(|c| c.get()), self.terminals.get(&id)) else {
            return;
        };
        let rows = terminal.grid_size().1 as f32 * f32::from(self.cell.height);
        let top = terminal::grid_origin(bounds.origin, self.scale).y;
        let lines = edge_scroll(f32::from(at.y - top), rows, self.cell.height.into());
        if let (true, Some(cell)) = (lines != 0, self.cell_under(id, at)) {
            terminal.select_scrolling(lines, cell);
            cx.notify();
        }
    }

    /// A pane drag moved: note the drop zone under the pointer, to draw it and to drop there.
    fn pane_drag_move(&mut self, source: PaneId, at: gpui::Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        // A live window would cover its pane's drop zones: park it. A click makes it live again.
        if self.model.live.is_some() {
            self.dispatch(Action::Leave, self.input, window, cx);
        }
        let drop_at = self.drop_zone(source, at);
        if drop_at != self.drop_at {
            self.drop_at = drop_at;
            cx.notify();
        }
    }

    /// The drawn pane under `at`, other than the dragged one, and the zone of it `at` is in.
    fn drop_zone(&self, source: PaneId, at: gpui::Point<Pixels>) -> Option<(PaneId, Zone)> {
        let drawn = self.model.drawn_panes();
        let under = |id: &PaneId| Some((*id, self.frames.get(id)?.get())).filter(|(_, b)| b.contains(&at));
        let (id, bounds) = drawn.iter().filter(|id| **id != source).find_map(under)?;
        let local = at - bounds.origin;
        Some((id, Zone::at(local.x / bounds.size.width, local.y / bounds.size.height)))
    }

    /// The terminal cell under a window position, from the same bounds the grid is painted in.
    fn cell_under(&self, id: PaneId, position: gpui::Point<Pixels>) -> Option<CellPoint> {
        let (bounds, terminal) = (self.cells.get(&id)?.get(), self.terminals.get(&id)?);
        let local = position - terminal::grid_origin(bounds.origin, self.scale);
        let cell = (self.cell.width.into(), self.cell.height.into());
        Some(cell_at(local.x.into(), local.y.into(), cell, terminal.grid_size()))
    }

    /// List mode takes every key but ⌘ shortcuts: they move over the bar's rows and act on one.
    fn list_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.platform {
            return; // ⌘ shortcuts still reach their bindings; ⌘⌃E leaves
        }
        cx.stop_propagation();
        let about = self.applet_about_end();
        // Space on a changed file: done, or not.
        if key.key == "space"
            && !event.is_held
            && !key.modifiers.control
            && !key.modifiers.alt
            && self.model.sidebar() == Some(Section::Changes)
            && self.model.rail_focus.is_none()
            && let Some(row) = self.model.changes_selected()
        {
            self.dispatch(Action::ChangesDone { row }, self.input, window, cx);
            return cx.notify();
        }
        // Vim's motions: counts, `gg`, `G`, ⌃d ⌃u ⌃f ⌃b. Not on a rail; held, only ⌃d and the like.
        let vim = viewer::key_name(event).filter(|name| !event.is_held || name.starts_with("ctrl-"));
        if let Some(key) = vim
            && let Some(takes) = self.model.list_vim(&key)
        {
            // Pages are rows on show, none in the Calendar (its blocks are no rows).
            let rows = f32::from(self.list_scroll.bounds().size.height) / ROW;
            let page = if self.model.sidebar() == Some(Section::Calendar) { 0 } else { rows as u32 };
            self.dispatch(Action::ListVim { key, page }, self.input, window, cx);
            if takes {
                if self.model.sidebar() == Some(Section::Calendar) {
                    self.reveal_meeting();
                } else {
                    self.reveal_pending.set(true);
                }
                return cx.notify();
            }
        }
        // ⌃X is not `x`. A held key only moves: one press dismisses or opens one row.
        let pressed = list_key(&key.key, key.modifiers.shift).filter(|_| !key.modifiers.control && !key.modifiers.alt);
        let repeats = |key: &ListKey| matches!(key, ListKey::Move(_));
        let pressed = pressed.filter(|key| !event.is_held || repeats(key));
        // On the left rail's …, ↵ and → open its menu where it is drawn.
        if self.model.rail_focus == Some(RailFocus::More)
            && matches!(pressed, Some(ListKey::Open { .. } | ListKey::Side(1)))
        {
            return self.open_rail_more(window, cx);
        }
        // On an empty section's row ↵ adds, as its click does.
        if matches!(pressed, Some(ListKey::Open { .. }))
            && self.model.rail_focus.is_none()
            && let Some(at) = self.model.empty_selected()
        {
            self.empty_act(at, window, cx);
            return cx.notify();
        }
        let action = match pressed {
            Some(ListKey::Move(delta)) => Action::ListMove { delta },
            // In Repos: a new worktree of the selected row's repository.
            Some(ListKey::Add) if self.model.sidebar() == Some(Section::Repos) => {
                if let Some(path) = self.model.selected_repo() {
                    self.add_worktree(&path, window, cx);
                }
                return cx.notify();
            }
            Some(ListKey::Add) => return,
            Some(ListKey::Open { down }) => Action::ListChoose { axis: if down { Axis::Down } else { Axis::Right } },
            Some(ListKey::Section(delta)) => {
                self.refresh_lists(cx); // the section it lands on shows what is there now
                self.dispatch(Action::Tick { now: now_ms() }, Origin::System, window, cx);
                Action::ListSection { delta }
            }
            Some(ListKey::Snooze) => Action::ListSnooze { until: now_ms().saturating_add(SNOOZE_MS) },
            Some(ListKey::Hold) => Action::ListHold,
            Some(ListKey::Dismiss) => Action::ListDismiss,
            Some(ListKey::Undo) => Action::ListUndo,
            Some(ListKey::Leave) => Action::LeaveList,
            // On a rail ← and → cross zones; in the Calendar they change its day; elsewhere nothing.
            Some(ListKey::Side(side)) if self.model.rail_focus.is_some() => {
                Action::FocusDir { dir: if side < 0 { Dir::Left } else { Dir::Right } }
            }
            Some(ListKey::Side(side)) if self.model.sidebar() == Some(Section::Calendar) => {
                let step = if side < 0 { DayStep::Back } else { DayStep::Forward };
                Action::CalendarDay { step }
            }
            // In Repos ← folds the selected row's repository under its name, → unfolds it.
            Some(ListKey::Side(side)) if self.model.sidebar() == Some(Section::Repos) => {
                let Some(path) = self.model.selected_repo() else { return };
                Action::RepoFold { path, fold: Some(side < 0) }
            }
            // In Agents, the same for the selected row's agent.
            Some(ListKey::Side(side)) if self.model.sidebar() == Some(Section::Agents) => {
                let Some(name) = self.model.selected_agent() else { return };
                Action::AgentFold { name, fold: Some(side < 0) }
            }
            Some(ListKey::Today) if self.model.sidebar() == Some(Section::Calendar) => {
                Action::CalendarDay { step: DayStep::Today }
            }
            Some(ListKey::About) if self.model.sidebar() == Some(Section::Apps) => {
                return self.applet_about(about, cx);
            }
            Some(ListKey::Base) if self.model.sidebar() == Some(Section::Changes) => {
                return self.open_row_menu(MenuOf::ChangesBase, true, window, cx);
            }
            Some(ListKey::Side(_) | ListKey::Today | ListKey::Base | ListKey::About) | None => return,
        };
        self.dispatch(action, self.input, window, cx);
        if self.model.sidebar() == Some(Section::Calendar) {
            self.reveal_meeting();
        } else {
            self.reveal_pending.set(true);
        }
        cx.notify();
    }

    /// "Dismissed · Undo" over the task rows of Tasks and Machines.
    fn task_undo_line(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let notice = self.model.undo_offer?;
        let line = self.undo_line("task-undo", notice.moved.title());
        Some(line.mb_1().on_click(cx.listener(|this, _, window, cx| this.click_undo(window, cx))))
    }

    /// ⌘J: the next task that needs you.
    fn next_task(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::Tick { now: now_ms() }, self.input, window, cx);
        self.dispatch(self.model.next_needs_you(), self.input, window, cx);
    }

    /// Reads the running apps and the Repos list again.
    fn refresh_lists(&mut self, cx: &mut Context<Self>) {
        self.refresh_apps();
        self.offer_installed(cx);
        self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
        self.status_git.forget();
    }

    /// Visual mode takes every key but ⌘ shortcuts: vi keys move, select, copy and leave.
    fn visual_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.platform {
            return; // ⌘ shortcuts still reach their bindings; ⌘⇧C leaves
        }
        cx.stop_propagation();
        let Some(id) = self.model.visual else { return };
        let (Some(terminal), Some(action)) = (self.terminals.get(&id), visual_key(&key.key, key.key_char.as_deref()))
        else {
            return;
        };
        match action {
            VisualKey::Move(motion) => terminal.visual_move(motion),
            VisualKey::Select => terminal.visual_select(false),
            VisualKey::SelectLines => terminal.visual_select(true),
            VisualKey::Copy => {
                if let Some(text) = terminal.selected() {
                    self.copy_text(text, Some(id), Verb::Copied, cx);
                }
                self.dispatch(Action::LeaveVisual, self.input, window, cx);
            }
            VisualKey::Exit => drop(self.dispatch(Action::LeaveVisual, self.input, window, cx)),
        }
        cx.notify();
    }

    /// ⌘C: copies the open text field's selection, else the focused terminal's, in visual mode too. With nothing selected it
    /// does nothing.
    fn copy(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The conversation page's selection, unless the composer has one and was used last (`chat_page`).
        if self.web_edit(web::WebEdit::Copy)
            || ((self.chat_page_pressed() || !self.field_selected()) && self.chat_page_copy())
            || self.field_copy(false, window, cx)
            || self.viewer_copy(cx)
        {
            return;
        }
        let Some(id) = self.copy_pane() else { return };
        let Some(text) = self.terminals.get(&id).and_then(Terminal::selected) else { return };
        self.copy_text(text, Some(id), Verb::Copied, cx);
    }

    /// A key let go, to the page with the keyboard.
    pub(crate) fn web_key_up(&self, event: &gpui::KeyUpEvent) {
        if let Some(id) = self.model.keyboard_web().filter(|_| self.input == Origin::User) {
            self.web.key_up(id, &event.keystroke);
        }
    }

    /// An Edit menu command to the web pane with the keyboard, if one has it: true then. Its
    /// clipboard's (copy, cut, paste) only as the user's: a client never hands a page the clipboard.
    fn web_edit(&self, edit: web::WebEdit) -> bool {
        let id = self.model.keyboard_web();
        let clipboard = matches!(edit, web::WebEdit::Copy | web::WebEdit::Cut | web::WebEdit::Paste);
        if let Some(id) = id.filter(|_| !clipboard || self.input == Origin::User) {
            self.web.edit(id, edit);
        }
        id.is_some()
    }

    /// The terminal ⌘C copies from, while it has a selection: Copy in the Edit menu is on with it.
    fn copy_pane(&self) -> Option<PaneId> {
        let id = self.model.visual.or_else(|| self.model.keyboard_terminal())?;
        self.terminals.get(&id)?.has_selection().then_some(id)
    }

    /// Tells the core the time now, and gives a meeting alert that time brought (`Effect::MeetingAlert`).
    /// The rest (a closed workspace's panes) waits for the next dispatch, which has a window.
    fn tick_now(&mut self) {
        for effect in self.model.update(Action::Tick { now: now_ms() }.sent_by(Origin::System)) {
            self.meeting_effect(&effect);
            if !matches!(effect, Effect::MeetingAlert { .. } | Effect::OpenLink { .. }) {
                self.held_effects.push(effect);
            }
        }
    }

    /// Every copy of ottospace's: to the clipboard, then the notice that says so (`clip::Clip`).
    /// `pane`: where the text came from, which pulses. None: a text field or a chat's Copy.
    pub(crate) fn copy_text(&mut self, text: String, pane: Option<PaneId>, verb: Verb, cx: &mut Context<Self>) {
        let amount = clip::Amount::of(&text);
        // A terminal's selection: its cells pulse.
        let range = pane.and_then(|id| self.terminals.get(&id)).and_then(Terminal::selection_range);
        self.clipboard.copy(text, cx);
        self.clip_reduced = ottospace_mac::meeting::reduce_motion();
        // The notice has no effects, so needs no window: a chat's Copy button has none to give.
        self.tick_now();
        self.model.update(Action::Copied { pane, verb, amount, range }.sent_by(self.input));
        cx.notify();
    }

    /// What a copy or paste in pane `id` lights now (`Clip::lights`), and how strongly (`Clip::glow`).
    fn clip_lights(&self, id: PaneId) -> Option<(clip::Lights, f32)> {
        let now = now_ms();
        let clip = self.model.clip.as_ref().filter(|clip| clip.pane == Some(id) && clip.shows(now))?;
        let lit = match self.terminals.get(&id) {
            Some(terminal) => {
                let ((cols, rows), back) = (terminal.grid_size(), terminal.scrollback().0);
                clip.lights(terminal.selection_range(), back, rows, cols)
            }
            None => clip::Lights { cells: Vec::new(), ring: true },
        };
        Some((lit, clip.glow(now, self.clip_reduced)))
    }

    /// ⌘V: pastes the clipboard's text into the open text field, else the focused terminal.
    /// There the core decides: the user's alone.
    fn paste(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.web_edit(web::WebEdit::Paste) || self.field_paste(window, cx) {
            return;
        }
        let text = self.clipboard.text(cx);
        if self.talk_paste(text.clone()) || self.viewer_paste(text.clone(), window, cx) {
            return;
        }
        let (Some(pane), Some(text)) = (self.model.keyboard_terminal(), text) else { return };
        let amount = clip::Amount::of(&text);
        self.pasting = Some((pane, text));
        self.clip_reduced = ottospace_mac::meeting::reduce_motion();
        self.dispatch(Action::Paste { pane, amount }, self.input, window, cx);
        // Refused, or pasted: nothing waits.
        self.pasting = None;
    }

    /// ⌘E / ⌘⇧E: the picker for a pane right of / below the focused one; either closes an open one.
    fn toggle_picker(&mut self, axis: Axis, window: &Window, cx: &mut Context<Self>) {
        if self.model.picker.is_some() {
            self.dispatch(Action::ClosePicker, self.input, window, cx);
        } else {
            self.open_picker(axis, false, window, cx);
        }
    }

    /// A top-bar split button: the picker.
    pub(crate) fn top_button(&mut self, axis: Axis, window: &Window, cx: &mut Context<Self>) {
        self.open_picker(axis, false, window, cx);
    }

    /// Opens the pane picker: a terminal, then each running app.
    fn open_picker(&mut self, axis: Axis, new_tab: bool, window: &Window, cx: &mut Context<Self>) {
        self.refresh_apps();
        // What `refresh_apps` just listed: running apps.
        let apps = self.apps.iter().map(|app| PickItem::App { name: app.name.clone() });
        // A test run's made-up running apps (it runs none of its own).
        let apps = apps.chain(pick::fixture_apps().into_iter().map(|app| PickItem::App { name: app.name }));
        let items =
            [PickItem::Terminal, PickItem::File, PickItem::City, PickItem::Web].into_iter().chain(apps).collect();
        self.offer_installed(cx);
        self.dispatch(Action::OpenPicker { axis, new_tab, items }, self.input, window, cx);
    }

    /// While the picker is open it takes every key: text edits the filter, ↑↓ move, enter opens.
    /// ⌘ shortcuts the filter does not use still reach their bindings.
    fn picker_key(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let action = |key| match key {
            FilterKey::Close => Action::ClosePicker,
            FilterKey::Choose => Action::PickerChoose { index: None },
            FilterKey::Move(delta) => Action::PickerMove { delta },
        };
        self.filtered_list_key(event, action, window, cx);
    }

    /// The key reference, from the keymap: the keys not yet known first, each with a bar of its
    /// recent use, and the known ones folded under `Known · n`. ⌘/ or Esc or a click closes it.
    fn render_keys(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (reference, texts) = self.key_reference(cx);
        let line = |line: &Line| {
            let (keys, what, fill) = match line {
                Line::Key { binding, fill } => {
                    (texts.get(binding).cloned().unwrap_or_default(), binding.label(), *fill)
                }
                Line::Note { keys, what } => (keys.to_string(), *what, 0.),
            };
            div()
                .flex()
                .gap_3()
                .text_sm()
                .child(
                    div()
                        .w(px(112.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text_color(rgb(theme::TEXT)).child(keys))
                        .child(key_use::bar(fill)),
                )
                // A long line wraps in a narrow window.
                .child(div().min_w_0().text_color(rgb(theme::MUTED)).child(what))
        };
        let group = |title: String, lines: &[Line]| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(rgb(theme::PRIMARY)).child(title))
                .children(lines.iter().map(line))
        };
        let groups: Vec<(String, &[Line])> =
            reference.groups.iter().map(|(of, lines)| (of.label().to_uppercase(), &lines[..])).collect();
        let columns = key_use::columns(&groups, 3).into_iter().map(|column| {
            div().w(px(280.)).flex().flex_col().gap_4().children(column.into_iter().map(|(t, l)| group(t.clone(), l)))
        });
        let columns = div().flex().gap_8().children(columns);
        let known = (!reference.known.is_empty()).then(|| {
            let open = reference.known_open;
            let header = div()
                .id("keys-known")
                .relative()
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .hover(|d| d.text_color(rgb(theme::TEXT)))
                .cursor_pointer()
                .child(format!("{} Known · {}", if open { "▾" } else { "▸" }, reference.known.len()))
                .child(mark(&self.marks, Mark::KeysKnown))
                // Not the backdrop's: a click anywhere else closes the reference.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(Action::KeysKnown, this.input, window, cx);
                    }),
                );
            let lines =
                key_use::columns(&reference.known.iter().map(|l| ((), std::slice::from_ref(l))).collect::<Vec<_>>(), 3);
            let rows = lines.into_iter().map(|column| {
                div().w(px(280.)).flex().flex_col().gap_1().children(column.into_iter().map(|(_, l)| line(&l[0])))
            });
            div().flex().flex_col().gap_2().child(header).when(open, |d| d.child(div().flex().gap_8().children(rows)))
        });
        let body = div().p_4().flex().flex_col().gap_6().child(columns).children(known);
        // No taller than the window: the list scrolls inside the panel.
        let panel = dialog::panel(theme::BORDER_STRONG).min_h_0().max_w_full().flex().flex_col().overflow_hidden();
        // The columns keep their height inside the list: a flex row would stretch them to its own.
        let list = div().id("keys-rows").flex_1().overflow_y_scroll().child(body);
        let panel = panel.child(self.bars.rounded(
            "keys",
            list,
            scrollbar::Fade {
                radius: (dialog::RADIUS - 1., dialog::RADIUS - 1.),
                ..scrollbar::Fade::to(theme::RAISED)
            },
        ));
        dialog::backdrop("keys-backdrop", ui::dialog::DIM, Action::CloseKeys, cx)
            .p_6()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(panel)
    }

    /// Opens the new-task box: ⌘N, or a click on the home screen's line.
    fn new_task(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The repositories as they are now, for `>name`; what is open, for `^name`.
        self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
        self.tell_compose_context(cx);
        self.dispatch(Action::OpenCompose { text: String::new() }, self.input, window, cx);
    }

    /// A repository's →: its workspace, the new-task box there; its + (no `axis`): the box here
    /// (`Action::RepoNewTask`), as ⌘N reads the repositories first. The user's alone: the core refuses a client's.
    fn repo_new_task(&mut self, path: String, axis: Option<Axis>, window: &Window, cx: &mut Context<Self>) {
        self.read_for_box(cx);
        self.dispatch(Action::RepoNewTask { path, axis }, self.input, window, cx);
    }

    /// A project's +: the box with it picked (`Action::ProjectNewTask`), as ⌘N reads the repositories first.
    fn project_new_task(&mut self, path: String, window: &Window, cx: &mut Context<Self>) {
        self.read_for_box(cx);
        self.dispatch(Action::ProjectNewTask { path }, self.input, window, cx);
    }

    /// The box is about to open: the repositories as they are now, for `>name`; what is open, for `^name`.
    pub(crate) fn read_for_box(&mut self, cx: &mut Context<Self>) {
        self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
        self.tell_compose_context(cx);
    }

    /// A machine's + New task: the box with it picked (`Action::MachineNewTask`), as ⌘N reads the repositories first.
    pub(crate) fn machine_new_task(
        &mut self,
        worker: ottospace_core::workers::WorkerId,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.read_for_box(cx);
        self.dispatch(Action::MachineNewTask { worker }, self.input, window, cx);
    }

    /// The + on a group's name in Tasks: the box with it picked (`Action::GroupNewTask`), as ⌘N reads the repositories first.
    pub(crate) fn group_new_task(&mut self, group: Option<String>, window: &Window, cx: &mut Context<Self>) {
        self.read_for_box(cx);
        let view = self.model.tasks_shown();
        self.dispatch(Action::GroupNewTask { view, group }, self.input, window, cx);
    }

    /// "Done · <task>"'s New task here: as ⌘N, but the user's alone (the core refuses a client's).
    fn new_task_here(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
        self.tell_compose_context(cx);
        self.dispatch(Action::DoneNewTask, self.input, window, cx);
    }

    /// The picker dropdown, under the split buttons. A click outside it closes it.
    fn render_picker(&self, picker: &Picker, cx: &mut Context<Self>) -> AnyElement {
        if picker.transcribe {
            return self.render_sound_picker(picker, cx);
        }
        if let Some(app) = &picker.app {
            return self.render_window_picker(picker, app, cx);
        }
        let selected = picker.selected;
        let rows = picker.matches().into_iter().enumerate().map(|(i, item)| {
            let (tag, color) = match item {
                PickItem::Terminal => ("TERM", theme::PRIMARY),
                PickItem::File => ("FILE", theme::PRIMARY),
                PickItem::City => ("CITY", theme::PRIMARY),
                PickItem::Web => ("WEB", theme::PRIMARY),
                PickItem::App { .. } => ("APP", theme::APP),
                PickItem::Closed { .. } => ("APP", theme::MUTED),
                PickItem::Sound { .. } | PickItem::Window { .. } | PickItem::NewWindow { .. } => ("APP", theme::APP),
            };
            dialog::filter_row(("pick", i), i == selected)
                .child(match item {
                    // An app shows its icon where the tag would be.
                    // A running app's icon is kept by its name, one that is not by its bundle.
                    PickItem::App { name: key } | PickItem::Closed { path: key, .. }
                        if self.icons.contains_key(key) =>
                    {
                        div().w(px(36.)).child(self.app_icon(key))
                    }
                    _ => div().w(px(36.)).text_xs().text_color(rgb(color)).child(tag),
                })
                .child(item.label().to_string())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::PickerChoose { index: Some(i) }, this.input, window, cx);
                }))
        });
        let mut rows: Vec<AnyElement> = rows.map(IntoElement::into_any_element).collect();
        // Once something is typed, the apps that are not running come under a heading.
        let closed = |item: &&PickItem| matches!(item, PickItem::Closed { .. });
        if let Some(at) = picker.matches().iter().position(closed).filter(|_| !picker.query.text().is_empty()) {
            let heading = div().px_3().pt_2().pb_1().text_xs().text_color(rgb(theme::MUTED)).child("NOT RUNNING");
            rows.insert(at, heading.into_any_element());
        }
        self.picker_panel(320., picker_title(picker).into(), rows, "No match", cx)
    }

    /// ⌘E's dropdown, `width` wide: `title` and the filter over `rows`. A click outside closes it.
    fn picker_panel(
        &self,
        width: f32,
        title: SharedString,
        rows: Vec<AnyElement>,
        empty: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = dialog::floating(width).absolute().top(px(TOP_BAR + 6.)).right(px(8.)).max_h(px(420.));
        let header = div()
            .h(px(34.))
            .text_xs()
            .child(div().flex_none().text_color(rgb(theme::PICK)).child(title))
            .child(self.render_field("type to filter", cx));
        let panel = self.list_panel(panel, header, "picker", rows, empty);
        dialog::backdrop("picker-backdrop", ui::dialog::DIM_ANCHORED, Action::ClosePicker, cx)
            .child(panel)
            .into_any_element()
    }

    /// The transcript's picker ("Transcribe a window…"), in ⌘E's style: each app that can play
    /// sound and its windows, the one playing now first and marked. A pick hears that app.
    fn render_sound_picker(&self, picker: &Picker, cx: &mut Context<Self>) -> AnyElement {
        let selected = picker.selected;
        let rows = picker.matches().into_iter().enumerate().filter_map(|(i, item)| {
            let PickItem::Sound { name, window, playing, .. } = item else { return None };
            let icon = match self.icons.contains_key(name) {
                true => div().w(px(28.)).flex_none().child(self.app_icon(name)),
                false => div().w(px(28.)).flex_none(),
            };
            let label = match window {
                Some((window, _)) => format!("{name} · {window}"),
                None => name.clone(),
            };
            let now = playing.then(|| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(rgb(theme::RECORDING))
                    .child(div().size(px(6.)).rounded_full().bg(rgb(theme::RECORDING)))
                    .child("sound now")
            });
            let row = dialog::filter_row(("pick", i), i == selected)
                .child(icon)
                .child(div().flex_1().min_w_0().truncate().child(label))
                .children(now)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.dispatch(Action::PickerChoose { index: Some(i) }, this.input, window, cx);
                }));
            Some(row.into_any_element())
        });
        let rows: Vec<AnyElement> = rows.collect();
        let panel = dialog::floating(360.).absolute().top(px(TOP_BAR + 6.)).right(px(8.)).max_h(px(420.));
        let header = div()
            .h(px(34.))
            .text_xs()
            .child(div().text_color(rgb(theme::PICK)).child("Listen to…"))
            .child(self.render_field("type to filter", cx));
        let foot = div()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child("↵ listen · Esc cancel · needn't be in a pane");
        let panel = self.list_panel(panel, header, "picker", rows, "No app to listen to").child(foot);
        dialog::backdrop("picker-backdrop", ui::dialog::DIM_ANCHORED, Action::ClosePicker, cx)
            .child(panel)
            .into_any_element()
    }

    /// Carries out `Effect::FillDisplay`. A run with hosting off changes no window: its own
    /// floats over the user's screen.
    fn fill_display(&mut self, on: bool, window: &Window, cx: &mut Context<Self>) {
        if !self.hosting {
            return;
        }
        // SAFETY: GPUI's own view, on the main thread.
        let at = ns_view(window).and_then(|view| unsafe { ottospace_mac::window::placement(view) });
        // Read first too: AppKit may push the window under a menu bar that comes back.
        if let (false, Some(filled)) = (on, &mut self.filled) {
            filled.left = at.as_ref().map(|at| at.window);
        }
        // The bars before anything that can fail: nothing leaves them away. `at` was read first:
        // `visible` is what they leave while they show.
        ottospace_mac::window::hide_bars(self.model.fill_display);
        // Kept from a turn before whose frame is still to come: its `before` is the true one.
        if let (true, None, Some(at)) = (on, self.filled, at) {
            let frame = fill::frame(at.screen, at.safe_top);
            self.filled = Some(Filled { before: at.window, frame, visible: at.visible, set: false, left: None });
        }
        let Some(view) = ns_view(window).map(|view| view as usize) else { return };
        // Not in this update: GPUI drops the resize AppKit reports while the app is borrowed,
        // and the layout keeps the old size (as its own `zoom_window` defers). By then the mode
        // may have turned again: the frame is the one the model asks for now.
        cx.spawn(async move |this, cx| {
            let Ok((on, Some(filled))) = this.update(cx, |this, _| (this.model.fill_display, this.filled)) else {
                return;
            };
            let view = view as *mut std::ffi::c_void;
            // SAFETY: the window's own view, alive while its workspace is; the main thread.
            if let Some(at) = unsafe { ottospace_mac::window::placement(view) } {
                let screens = recovery::screens();
                let now = filled.left.unwrap_or(at.window);
                let back = || fill::back(now, filled.frame, filled.before, &screens.visible, screens.main);
                unsafe { ottospace_mac::window::set_frame(view, if on { filled.frame } else { back() }) };
            }
            let _ = this.update(cx, |this, cx| {
                this.filled = this.filled.filter(|_| on).map(|filled| Filled { set: true, ..filled });
                cx.notify();
            });
        })
        .detach();
    }

    /// Ends the mode when the window no longer has its display's frame: dragged, zoomed, moved
    /// by the system, or the display changed under it.
    fn fill_holds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.filled.is_some_and(|filled| filled.set) || !self.model.fill_display {
            return;
        }
        // SAFETY: GPUI's own view, on the main thread.
        let at = ns_view(window).and_then(|view| unsafe { ottospace_mac::window::placement(view) });
        if at.is_some_and(|at| !fill::holds(at.window, fill::frame(at.screen, at.safe_top))) {
            self.dispatch(Action::FillEnded, Origin::System, window, cx);
        }
    }

    /// While the window fills its display: what the menu bar and the Dock leave when they show.
    fn bars_leave(&self) -> Option<ottospace_core::ax::Frame> {
        self.filled.filter(|_| self.model.fill_display).map(|filled| filled.visible)
    }

    /// Where a pane's window draws it, and what the bars leave there.
    fn pane_geo(&self, window: &Window, cx: &App) -> (Geo, Option<ottospace_core::ax::Frame>) {
        (Geo::of(window, cx), self.bars_leave())
    }

    /// A click on a pane body. An app pane goes live, then the click is replayed so it lands in
    /// the app (otherwise the first click is spent on the swap). Other panes just take focus.
    /// What a click on an app pane does is the core's `hosted::click` (`hosting` here).
    pub(crate) fn click_pane(&mut self, id: PaneId, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) {
        // While a picture is annotated, a click on another pane is a capture of that one.
        if self.model.annotated().is_some_and(|material| material.pane != Some(id)) {
            self.error = self.capture_pane(Some(id), self.input, window, cx).err();
            return cx.notify();
        }
        // Its own pane, in the moment before its picture is taken: the click is for the picture.
        if self.snapshot_pending(id) {
            return;
        }
        let left = self.left_on_activation == Some(id);
        let live = hosting::was_live(self.model.live == Some(id), left, event.first_mouse);
        // Choose first: going live reads the window's size, so the click is judged against what
        // the window covers now. A pane that is no app's only takes focus.
        if !live {
            self.choose_pane(id, window, cx);
        }
        let Some(hosted) = self.hosted.get(&id) else { return };
        let local = event.position - hosted.bounds.get().origin;
        let local = (f32::from(local.x) as f64, f32::from(local.y) as f64);
        let (x, y) = match hosting::click(live, local, (hosted.shown.width, hosted.shown.height)) {
            // A `mouse` request stays inside ottospace: it enters the app but does not click in it.
            Click::Replay(_) if self.injected => return,
            Click::Replay(at) => at,
            Click::Leave => {
                let pid = hosted.pid;
                // Explicit: the activation observer ignores the first 400 ms after going live.
                self.dispatch(Action::Leave, self.input, window, cx);
                // A `mouse` request must not bring ottospace forward either.
                if self.injected {
                    return;
                }
                // Soon after going live the app's activation may still be on its way: ottospace
                // takes the keyboard back once it has landed.
                cx.activate(true);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(250)).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.model.live.is_none() && ax::is_frontmost(pid) {
                            cx.activate(true);
                        }
                    });
                })
                .detach();
                return;
            }
            Click::Enter | Click::Nothing => return,
        };
        let origin = hosted.placed.origin;
        let at = CGPoint::new(origin.x + x, origin.y + y);
        let clicks = event.click_count as i64;
        cx.spawn(async move |_, cx| {
            // Give the window server a moment to put the real window under the cursor.
            cx.background_executor().timer(Duration::from_millis(80)).await;
            input::click(at, clicks);
        })
        .detach();
    }

    /// Left rail: one icon per section. The open section's icon is raised.
    fn render_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // Cells as wide as the rail, as tall as the list's header. The open section's cell has the
        // list's background, an accent bar at its left edge and no border on its right: it reads as
        // joined to the list.
        let sections = self.model.sections();
        // Calendar only while a calendar feed is set. The tools go to the foot (`Section::tool`).
        let (mut top, mut tools) = (Vec::new(), Vec::new());
        // A short window: the tools fold into one … (`rail_folded`).
        let folded = self.model.rail_folded();
        for (i, section) in sections.into_iter().enumerate() {
            match section.tool() {
                false => top.push(self.rail_section_cell(i, section, cx)),
                true if !folded => tools.push(self.rail_section_cell(i, section, cx)),
                true => {}
            }
        }
        if folded {
            tools.push(self.rail_more_cell(cx));
        }
        // The rail's height in cells under its divider, for the core's fold.
        let cells = self.rail_cells.clone();
        let note = move |bounds: Bounds<Pixels>, _: &mut Window, _: &mut gpui::App| {
            cells.set(Some(((f32::from(bounds.size.height) - RAIL_DIVIDER) / RAIL_CELL).max(0.) as usize));
        };
        div()
            .id("rail")
            .relative()
            .child(canvas(note, |_, _, _, _| {}).absolute().size_full())
            .w(px(RAIL))
            .h_full()
            // The raised cell's shadow falls on its neighbours, never over the list.
            .overflow_hidden()
            .flex()
            .flex_col()
            // The sections scroll in a short window: the tools under them stay in view.
            .child(
                div()
                    .id("rail-sections")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(top)
                    .child(div().flex_1().border_r_1().border_color(rgb(theme::BORDER))),
            )
            .child(self.rail_tools(tools, cx))
    }

    /// The left rail's …, its tools folded: a click or its label opens their menu. Raised while
    /// one of them is open.
    fn rail_more_cell(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let active = self.model.sidebar().is_some_and(Section::tool) || self.model.transcript_left();
        let recording = self.model.listen.on.as_ref().is_some_and(|on| on.status == ottospace_core::listen::Status::On);
        let state = ui::State::focus(self.model.rail_focus == Some(RailFocus::More));
        let colour = if active { theme::TEXT } else { theme::MUTED };
        ui::rail_cell("rail-more", ui::Side::Left, active.then_some(theme::PRIMARY), state)
            .child(div().text_lg().text_color(rgb(colour)).child("…"))
            .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("More".into()))))
            // What the folded cells would say: a meeting near, a tool that needs you, a recording.
            .when(recording && self.model.rail_transcript(), |d| d.child(drawer_rail::recording_dot()))
            .children(self.model.sections().contains(&Section::Calendar).then(|| self.calendar_rail_mark()).flatten())
            .children(
                self.model
                    .sections()
                    .into_iter()
                    .find(|s| s.tool() && self.model.section_marked(*s))
                    .map(|s| self.needs_you_dot(s)),
            )
            .child(self.controls.mark("rail:more"))
            .on_click(cx.listener(|this, _, window, cx| this.open_row_menu(MenuOf::RailTools, false, window, cx)))
    }

    /// The …'s menu by a key, the keys on its first tool. The opening key held does not take it.
    fn open_rail_more(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.open_row_menu(MenuOf::RailTools, true, window, cx);
        self.row_menu_spent = self.model.row_menu().is_some();
    }

    /// Tells the core the left rail's room as last laid out: a resize may fold or unfold its tools.
    fn sync_rail_room(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(cells) = self.rail_cells.get() else { return };
        if self.model.rail_room() != Some(cells) {
            self.dispatch(Action::RailRoom { cells }, Origin::System, window, cx);
        }
    }

    /// A section's cell of the left rail: the open one raised, with an accent bar.
    fn rail_section_cell(&self, i: usize, section: Section, cx: &mut Context<Self>) -> Stateful<Div> {
        let (icon, label) =
            (self.section_icon(section), SharedString::from(self.model.section_title(section).to_string()));
        let control = if let Section::Own(id) = section { own_sections::rail_id(id) } else { rail_id(&label) };
        let active = self.model.sidebar() == Some(section);
        let accent = active.then_some(theme::PRIMARY);
        let state = ui::State::focus(self.model.rail_focus == Some(RailFocus::Left(section)));
        ui::rail_cell(("rail", i), ui::Side::Left, accent, state)
            .child(svg().path(icon).size(px(20.)).text_color(rgb(if active { theme::TEXT } else { theme::MUTED })))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(label.clone()))))
            .children((section == Section::Calendar).then(|| self.calendar_rail_mark()).flatten())
            .children((section == Section::Routines).then(|| self.routines_rail_mark()).flatten())
            .children((section == Section::Changes).then(|| self.changes_rail_mark()).flatten())
            .children(self.model.section_marked(section).then(|| self.needs_you_dot(section)))
            .child(self.controls.mark(control))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::ToggleSection { section }, this.input, window, cx);
            }))
    }

    /// A section's cell's dot while it needs the user (`section_marked`): at the icon's corner, as a
    /// badge's state dot.
    fn needs_you_dot(&self, section: Section) -> Div {
        // A 7-point dot centred on the 20-point icon's top right corner.
        let (top, right) = ((RAIL_CELL - 20.) / 2. - 3.5, (RAIL - 20.) / 2. - 3.5);
        let dot = div().absolute().top(px(top)).right(px(right)).size(px(7.)).rounded_full();
        let dot = dot.bg(rgb(theme::task(Group::NeedsYou))).border_1().border_color(rgb(theme::BACKGROUND));
        dot.child(mark(&self.marks, Mark::SectionDot(section)))
    }

    /// The strip over the rail and the section list: the traffic lights, and room to drag the
    /// window by.
    fn render_lights(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // No line runs up through it beside the window's buttons.
        let strip = div().relative().h(px(TOP_BAR)).flex_none().border_b_1().border_color(rgb(theme::BORDER));
        strip.child(mark(&self.marks, Mark::Strip)).on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, e: &MouseDownEvent, window, cx| {
                this.dispatch(Action::Leave, this.input, window, cx);
                this.bar_press(e, window);
            }),
        )
    }

    /// The bar's header, the same for every section: its name, + where the section can add
    /// something, and its pin. Its rail icon or ⌘⇧L collapses it.
    fn bar_header(&self, section: Section, looks: &Looks, cx: &mut Context<Self>) -> Stateful<Div> {
        let title = self.model.section_title(section).to_string();
        // What + adds, and its sneak id.
        let add = match section {
            Section::Tasks => Some(("New task · ⌘N", "bar:add")),
            Section::Repos => Some(("Add a repository…", "bar:add")),
            Section::Projects => Some(("New project, area or idea…", "bar:add")),
            Section::Routines => self.model.routines.dir.is_some().then_some(("New routine", "bar:add")),
            Section::Agents => self.model.agents_dir().is_some().then_some(("New agent", "bar:add")),
            Section::Apps => Some(("New app", "bar:add")),
            _ => None,
        };
        let add = add.map(|(tip, mark)| (SharedString::from(tip), mark)).or_else(|| {
            let Section::Own(id) = section else { return None };
            let titles: Vec<_> = self.model.own_offers(id, None).iter().map(|offer| offer.title.as_str()).collect();
            (!titles.is_empty()).then(|| (titles.join(", ").into(), "bar:add"))
        });
        let header = ui::panel_header(&title)
            // Beside the tab row, its foot on the row's line, not the pane headers' under it.
            .when(self.space_tabs_shown(), |d| d.h(px(SPACE_TABS)))
            .child(mark(&self.marks, Mark::BarHeader))
            // How many tasks wait for the user.
            .children(Some(self.model.needs_you()).filter(|n| section == Section::Tasks && *n > 0).map(|n| {
                let badge = div().ml_2().h(px(18.)).min_w(px(18.)).px_1().pt(px(1.)).flex_none().flex();
                let badge = badge.items_center().justify_center().rounded_full().bg(rgb(theme::SELECTED));
                badge.line_height(px(16.)).text_color(rgb(theme::task(Group::NeedsYou))).child(n.to_string())
            }))
            .children((section == Section::Tasks && !self.tasks_switch_under()).then(|| self.tasks_view_switch(cx)))
            .children((section == Section::Calendar).then(|| self.calendar_day_switch(cx)))
            .child(div().flex_1())
            .children((section == Section::Routines).then(|| self.routines_pause_button(cx)))
            .children((section == Section::Repos).then(|| self.repos_clean_button(looks, cx)).flatten())
            .children(add.map(|(tip, mark)| {
                ui::button("bar-add", ui::Button::Ghost(ui::Face::Icon("icons/plus.svg")), ui::State::Rest)
                    .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))))
                    // Tasks' + is ⌘N: sneak mode shows the key.
                    .child(self.controls.mark_key(mark, new_task_key(cx).filter(|_| section == Section::Tasks)))
                    .on_click(cx.listener(move |this, _, window, cx| this.bar_add(section, window, cx)))
            }))
            .child(self.sidebar_pin_button(cx));
        header.id("bar-head")
    }

    /// Repos' header, while any worktree is ready to delete (`done_worktrees`): `3 done`, which
    /// asks to delete them all (Delete Done Worktrees…). None: nothing drawn.
    fn repos_clean_button(&self, looks: &Looks, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let n = looks.rows.iter().filter(|look| look.done).count();
        let tip = format!(
            "Delete the {n} done worktree{}…: merged at their commit, or their task done",
            if n == 1 { "" } else { "s" }
        );
        let button = div()
            .id("bar-clean")
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .h(px(theme::CONTROL))
            .rounded_sm()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .hover(|s| s.bg(rgb(theme::SELECTED)).text_color(rgb(theme::TEXT)))
            .child(svg().path("icons/trash.svg").size(px(theme::ICON_SM)).flex_none().text_color(rgb(theme::MUTED)))
            .child(format!("{n} done"))
            .child(self.controls.mark("bar:clean"))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .on_click(
                cx.listener(|this, _, window, cx| drop(this.dispatch(Action::WorktreesDelete, this.input, window, cx))),
            );
        (n > 0).then_some(button)
    }

    /// A group's heading in a section, which its click folds (`fold`): `control` its sneak id, `tip` its hover, and
    /// `listed` its place among the list's rows.
    pub(crate) fn group_heading(
        &self,
        control: String,
        (open, listed): (bool, usize),
        (name, count): (String, usize),
        tip: Option<String>,
        fold: Action,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let state = ui::State::focus(self.model.list == Some(listed));
        ui::section_heading(SharedString::from(control.clone()), open, name, count, None, state)
            .when(listed > 0, |d| d.mt_1())
            .mb_1()
            .child(self.controls.mark(control))
            .when_some(tip, |d, tip| d.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into())))))
            .on_click(cx.listener(move |this, _, window, cx| drop(this.dispatch(fold.clone(), this.input, window, cx))))
    }

    /// A row where nothing is yet: a +, what it adds and its key, if any. `mark`: its sneak id.
    pub(crate) fn empty_row(
        &self,
        mark: String,
        label: impl Into<SharedString>,
        key: Option<&'static str>,
        selected: bool,
    ) -> Stateful<Div> {
        let plus = svg().path("icons/plus.svg").size(px(theme::ICON_SM)).flex_none();
        sidebar_row(SharedString::from(mark.clone()), selected)
            .child(plus.text_color(rgb(theme::PRIMARY)))
            .child(div().flex_1().child(label.into()))
            .children(key.map(row_meta))
            .child(self.controls.mark(mark))
    }

    /// An empty section's `at`th row (`ListRow::Empty`): its click is ↵ (`empty_act`).
    pub(crate) fn empty_add(
        &self,
        at: usize,
        mark: String,
        label: impl Into<SharedString>,
        key: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.empty_row(mark, label, key, self.model.list == Some(at))
            .on_click(cx.listener(move |this, _, window, cx| this.empty_act(at, window, cx)))
    }

    /// What the open section's `at`th empty row adds: its header's +, or the item of its + menu.
    fn empty_act(&mut self, at: usize, window: &Window, cx: &mut Context<Self>) {
        let act = match self.model.sidebar() {
            Some(Section::Repos) => [Action::RepoPickFolder, Action::CloneOpen].into_iter().nth(at),
            Some(Section::Projects) => crate::projects::EMPTY.get(at).map(|(.., add)| Action::ProjectAdd { add: *add }),
            Some(section @ (Section::Routines | Section::Apps)) => return self.bar_add(section, window, cx),
            Some(Section::Own(_)) => u8::try_from(at).ok().map(crate::own_sections::act_of_section),
            _ => None,
        };
        if let Some(act) = act {
            self.row_menu_act(act, window, cx);
        }
    }

    /// The header's +: a new task in Tasks, a repository to list in Repos, a menu in Projects.
    pub(crate) fn bar_add(&mut self, section: Section, window: &Window, cx: &mut Context<Self>) {
        match section {
            Section::Tasks => self.new_task(window, cx),
            Section::Repos => self.open_row_menu(MenuOf::ReposAdd, false, window, cx),
            Section::Projects => self.open_row_menu(MenuOf::ProjectsAdd, false, window, cx),
            Section::Routines => {
                // A first routine's folder: made now, so its agent can start in it.
                if let Some(dir) = crate::config::routines_dir() {
                    let _ = std::fs::create_dir_all(dir);
                }
                drop(self.dispatch(Action::RoutineNew, self.input, window, cx))
            }
            Section::Agents => self.agent_draft(Action::AgentDraft { name: None }, window, cx),
            Section::Apps => drop(self.dispatch(Action::AppletNew, self.input, window, cx)),
            Section::Own(id) if self.model.own_offers(id, None).len() == 1 => {
                self.row_menu_act(crate::own_sections::act_of_section(0), window, cx)
            }
            Section::Own(_) => self.own_menu(None, None, window, cx),
            _ => {}
        }
    }

    /// Local folder…: the system's folder picker. Only for the user: a client opens no panel over
    /// their work. Not in a test run (it counts the ask): nothing could answer the panel.
    pub(crate) fn pick_repo(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.input != Origin::User {
            self.error = Some(ottospace_core::settings::USERS_ALONE.into());
            return;
        }
        self.pick_folder("Add", window, cx, |this, path, window, cx| {
            this.add_repo(&path, Origin::User, window, cx);
            cx.notify();
        });
    }

    /// The system's folder picker, its button saying `prompt`; `then` with the one chosen. A test run only
    /// counts the ask.
    pub(crate) fn pick_folder(
        &mut self,
        prompt: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            self.folder_picks += 1;
            return;
        }
        let options =
            gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(prompt.into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update_in(cx, |this, window, cx| then(this, path, window, cx));
        })
        .detach();
    }

    /// "Add Folder to Repos": the focused terminal's folder, else the folder the tab's task works
    /// in; its repository joins the list.
    fn add_focused_folder(&mut self, window: &Window, cx: &mut Context<Self>) {
        let cwd = self.model.focused.and_then(|id| self.terminals.get(&id)).and_then(|t| t.cwd());
        let task = || self.model.tab_task().and_then(|id| self.model.task_worktree(id)).map(PathBuf::from);
        match cwd.map(PathBuf::from).or_else(task) {
            Some(dir) => self.add_repo(&dir, self.input, window, cx),
            None => self.error = Some("No folder here: focus a terminal, or a task's tab".into()),
        }
        cx.notify();
    }

    /// A folder for the Repos list: resolved first (links, `..`), only a directory, then the
    /// repository it is in (`/code/app/src` → `/code/app`; a worktree's → its repository's). The
    /// core decides what to do with what is found there.
    fn add_repo(&mut self, path: &Path, origin: Origin, window: &Window, cx: &mut Context<Self>) {
        let dir =
            path.canonicalize().ok().filter(|dir| dir.is_dir()).map(|dir| repos::repository_of(&dir).unwrap_or(dir));
        let Some(dir) = dir.as_deref().and_then(Path::to_str) else {
            self.error = Some(format!("Not a directory: {}", path.display()));
            return;
        };
        let found = repos::found_in(Path::new(dir));
        self.change_repos(Action::RepoAdd { dir: dir.into(), found }, origin, window, cx);
    }

    /// Worktrees git made, or did not: the list is read again; a made one opens, a failure is said.
    fn take_worktrees(&mut self, window: &Window, cx: &mut Context<Self>) {
        // A lock or unlock done: the list read again; a failure said.
        let locked: Vec<Result<(), String>> = self.locks.1.try_iter().collect();
        for said in locked {
            self.error = said.err().or(self.error.take());
            self.dispatch(Action::SetRepos { repos: repos::scan() }, Origin::System, window, cx);
            cx.notify();
        }
        let read: Vec<_> = self.branches.1.try_iter().collect();
        for (repo, branches) in read {
            self.dispatch(Action::SetBranches { repo, branches }, Origin::System, window, cx);
            cx.notify();
        }
        let removed: Vec<worktree::Removed> = self.removals.1.try_iter().collect();
        for worktree::Removed { task, path, kept, changes } in removed {
            self.dispatch(Action::WorktreeRemoved { task, path, kept, changes }, Origin::System, window, cx);
            cx.notify();
        }
        let made: Vec<worktree::Made> = self.worktrees.1.try_iter().collect();
        for worktree::Made { repo, asked, fresh, taken, left, result } in made {
            let repos = repos::scan();
            // Made from a repository listed only as a worktree of another: not in the list to open.
            // A bug report's repository need not be listed (`developer.ottospace_repo`): made
            // where it was asked, in `worktrees_dir`.
            let result = result.and_then(|path| {
                let listed = repos.iter().any(|r| r.worktrees.iter().any(|w| w.path == path));
                if listed || (self.model.bug_worktree(&asked) && path == asked) {
                    Ok(path)
                } else {
                    Err(format!("Made {path}: its repository is not listed"))
                }
            });
            // What a call's member is told of its worktree, or its call why it has none.
            let why = result.as_ref().err().cloned();
            if why.is_some() || !left.is_empty() {
                let said = Action::CallWorktree { asked: asked.clone(), left, why };
                self.dispatch(said, Origin::System, window, cx);
            }
            match result {
                Ok(path) => {
                    let made = Action::WorktreeAdded { repo, path, asked, fresh, repos };
                    drop(self.dispatch(made, Origin::System, window, cx))
                }
                // Taken: the core asks for the next pair, unsaid; past its tries it says why. A timed start's: the core says it.
                Err(why) => {
                    if !(taken && self.model.retries_worktree(&asked, &repos) || self.model.times_worktree(&asked)) {
                        self.error = Some(why);
                    }
                    self.dispatch(Action::WorktreeFailed { asked, fresh, taken, repos }, Origin::System, window, cx);
                }
            }
            cx.notify();
        }
    }

    /// Pull requests: asked for while the Repos section is open (`prs::due`), the Tasks section's
    /// tasks' repositories while it is (its rows' marks), else the open chat's repository's (its
    /// header's mark) or the open Changes section's, a review list's on show, and one whose own city is
    /// (`city_prs`: their files too); what gh said, to the core. `"repos_prs": "off"`: none read, and none shown.
    fn tick_prs(&mut self, window: &Window, cx: &mut Context<Self>) {
        let setting = config::live().repos_prs.unwrap_or_default();
        if setting == ottospace_core::prs::Setting::Off {
            for repo in self.model.prs.iter().map(|(repo, ..)| repo.clone()).collect::<Vec<_>>() {
                let none = Action::SetPrs { repo, prs: Vec::new(), branches: Vec::new() };
                self.dispatch(none, Origin::System, window, cx);
            }
            // None to pick from, and no strip to leave one by.
            for root in self.model.picked_roots() {
                self.dispatch(Action::ChangesPr { root, number: None }, Origin::System, window, cx);
            }
            self.pr_note = None;
            // What was asked before is dropped, and the user's ↻ over.
            for read in self.prs.take(now_ms()).into_iter().filter(|read| read.pressed) {
                self.dispatch(Action::PrsRefreshed { repo: read.repo, why: None }, Origin::System, window, cx);
            }
            return;
        }
        let checkouts = |repo: &Repo| repo.checkouts().into_iter().map(|c| (c.path, c.branch)).collect();
        let listed = self.model.sidebar() == Some(Section::Repos);
        let talk = self.model.talk_lane();
        // Tabs in panes: else the header's checkout (`header_where`), its mark.
        // The Changes section open: its checkout's, for its pull request's stack.
        let changes = self.model.changes_root().filter(|_| self.model.sidebar() == Some(Section::Changes));
        let chat = talk.and_then(|subject| self.chat_checkout(&subject)).or_else(|| self.header_checkout());
        let chat = changes.map(String::from).or(chat);
        let of_chat = |repo: &&Repo| chat.as_ref().is_some_and(|c| repo.checkouts().iter().any(|k| k.path == *c));
        let chat = self.model.repos.iter().find(of_chat).map(|repo| repo.path.as_str());
        // The Tasks section open: the repositories its tasks work in, for each row's mark.
        let tasks = self.model.sidebar() == Some(Section::Tasks);
        let worked = if tasks { self.model.worked_checkouts() } else { Default::default() };
        let worked_in = |repo: &Repo| repo.checkouts().iter().any(|c| worked.contains(c.path.as_str()));
        let reviewed = self.model.repos.iter().filter(|repo| self.model.reviews_repo(repo));
        let reviewed: Vec<String> = reviewed.map(|repo| repo.path.clone()).collect();
        let cities = self.model.city_prs_wanted();
        let wanted = |repo: &&Repo| {
            let looked = reviewed.contains(&repo.path) || cities.contains(&repo.path);
            listed || chat == Some(repo.path.as_str()) || worked_in(repo) || looked
        };
        let repos = self.model.repos.iter().filter(wanted).map(|repo| (repo.path.clone(), checkouts(repo))).collect();
        let chat = chat.map(String::from);
        self.prs.ask(listed, chat.as_deref(), reviewed, &cities, repos, now_ms());
        for prs::Read { repo, result, pressed, unchecked, .. } in self.prs.take(now_ms()) {
            let unread = unchecked.then_some("new pushes came, the checks did not");
            let ended = pressed
                .then(|| Action::PrsRefreshed { repo: repo.clone(), why: result.as_ref().err().copied().or(unread) });
            match result {
                // The user's ↻ failed, or is on its way after this one: said then, and what was known stays.
                Err(_) if self.model.repo_refreshing(&repo) => {}
                // On show: its line says when GitHub does not answer.
                Err(why) if self.prs_watching(&repo) => {
                    self.pr_note = (setting == ottospace_core::prs::Setting::On).then_some(why);
                }
                Ok((prs, branches)) => {
                    self.pr_note = None;
                    self.dispatch(Action::SetPrs { repo, prs, branches }, Origin::System, window, cx);
                }
                // No marks from a read that failed; quiet unless asked for: a line only for an explicit `on`.
                Err(why) => {
                    self.pr_note = (setting == ottospace_core::prs::Setting::On).then_some(why);
                    let none = Action::SetPrs { repo, prs: Vec::new(), branches: Vec::new() };
                    self.dispatch(none, Origin::System, window, cx);
                }
            }
            if let Some(ended) = ended {
                self.dispatch(ended, Origin::System, window, cx);
            }
            cx.notify();
        }
    }

    /// The review threads of each pull request whose diff is open (`pr_threads`), to the core.
    fn tick_pr_threads(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.pr_threads.ask(self.model.prs_viewed());
        for action in self.pr_threads.take() {
            self.dispatch(action, Origin::System, window, cx);
            cx.notify();
        }
    }

    /// While the Repos section is open: each checkout's `HEAD` log, by one stat, so a commit pulses its dot.
    /// Off the main thread (a busy disk held it 1.1 s), one read at a time.
    fn read_heads(&mut self, cx: &mut Context<Self>) {
        if self.model.sidebar() != Some(Section::Repos) || self.heads_reading {
            return;
        }
        self.heads_reading = true;
        let begun = self.model.heads_forgotten();
        let paths: Vec<String> = self.model.repos.iter().flat_map(Repo::checkouts).map(|c| c.path.clone()).collect();
        let read = cx.background_executor().spawn(async move { repos::head_logs(paths) });
        cx.spawn(async move |this, cx| {
            let heads = read.await;
            let _ = this.update(cx, |this, cx| {
                this.heads_reading = false;
                // Repos closed or a checkout removed meanwhile: these lengths are too old.
                if this.model.heads_forgotten() != begun {
                    return;
                }
                let pulses = this.model.head_pulses();
                // Not `dispatch`, which draws again: only a new pulse does, once a second at most.
                this.model.update(Action::SetHeads { heads, at: now_ms(), calm: dial::calm() }.sent_by(Origin::System));
                if this.model.head_pulses() != pulses {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `a` on a repository in list mode: the field for a new worktree's branch, with the
    /// worktrees folder as the settings say now.
    pub(crate) fn add_worktree(&mut self, repo: &str, window: &Window, cx: &mut Context<Self>) {
        self.model.update(Action::SetRepoDirs { dirs: config::repo_dirs() }.sent_by(Origin::System));
        self.dispatch(Action::WorktreeEdit { repo: repo.into() }, self.input, window, cx);
    }

    /// "Remove" on a repository's name in the Repos section.
    pub(crate) fn remove_repo(&mut self, path: &str, window: &Window, cx: &mut Context<Self>) {
        self.change_repos(Action::RepoRemove { path: path.into() }, self.input, window, cx);
    }

    /// A directory added to the Repos list or taken off it. The list is read before, so what is
    /// listed already is known, and after, from the directories as they then are. If the
    /// settings were not written the directories are as before: the next try writes again.
    pub(crate) fn change_repos(&mut self, action: Action, origin: Origin, window: &Window, cx: &mut Context<Self>) {
        // A refused one (a client's) leaves the toast and the list alone.
        if self.model.refusal(&action, origin).is_some() {
            self.dispatch(action, origin, window, cx);
            return;
        }
        config::reread_repos();
        self.model.update(Action::SetRepoDirs { dirs: config::repo_dirs() }.sent_by(Origin::System));
        let before = self.model.repo_dirs.clone();
        self.error = None; // what the last try said is not about this one
        self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
        self.dispatch(action, origin, window, cx);
        if self.error.as_ref().is_some_and(|error| error.starts_with(Self::NOT_WRITTEN)) {
            self.model.update(Action::SetRepoDirs { dirs: before }.sent_by(Origin::System));
        }
        config::set_repo_roots(&self.model.repo_dirs);
        self.model.update(Action::SetRepos { repos: repos::scan() }.sent_by(Origin::System));
    }

    /// Reserve the row's height and keyboard position. Build its sidebar_row only inside the clip.
    /// Capture an ID or index and defer text, controls and lookups to build.
    fn virtual_row<R: gpui::Styled + IntoElement>(
        &self,
        at: Option<usize>,
        mark: Option<Mark>,
        height: f32,
        cx: &Context<Self>,
        build: impl FnOnce(&Self, &mut Context<Self>) -> R + 'static,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        let marks = self.marks.clone();
        let focus = at.filter(|&i| self.model.list == Some(i)).map(|_| self.list_focus.clone());
        canvas(
            move |bounds, window, cx| {
                // Match mark() and the focus probe inside list_row's one-point border.
                let inner = bounds.dilate(px(-1.));
                if let Some(mark) = mark {
                    marks.borrow_mut().insert(mark, inner);
                }
                if let Some(focus) = focus {
                    focus.set(Some(inner));
                }
                if !bounds.intersects(&window.content_mask().bounds) {
                    return None;
                }
                let mut row = view.update(cx, |this, cx| build(this, cx)).ok()?.w_full().into_any_element();
                row.prepaint_as_root(bounds.origin, bounds.size.map(gpui::AvailableSpace::Definite), window, cx);
                Some(row)
            },
            |_, row, window, cx| {
                if let Some(mut row) = row {
                    row.paint(window, cx);
                }
            },
        )
        .flex_none()
        .h(px(height))
        .into_any_element()
    }

    /// Secondary bar: the open section's list. Closable.
    fn render_bar(&self, section: Section, cx: &mut Context<Self>) -> impl IntoElement {
        let start = Instant::now();
        // What each Repos row says, found once for the frame.
        let looks = if section == Section::Repos { self.model.repo_looks(now_ms()) } else { Looks::default() };
        let header = self.bar_header(section, &looks, cx);
        let body = ui::reveal_scope(&self.list_focus, || match section {
            Section::Repos => self.render_repos(&looks, cx).into_any_element(),
            Section::Tasks => self.render_tasks(cx).into_any_element(),
            Section::Calendar => self.render_calendar(cx).into_any_element(),
            Section::Projects => self.render_projects_section(cx).into_any_element(),
            Section::Routines => self.render_routines_section(cx).into_any_element(),
            Section::Factories => self.render_factories_section(cx).into_any_element(),
            Section::Apps => self.render_applets_section(cx).into_any_element(),
            Section::History => self.render_history_section(cx).into_any_element(),
            Section::Agents => self.render_agents_section(cx).into_any_element(),
            Section::Changes => self.render_changes_section(cx).into_any_element(),
            Section::Machines => self.render_machines_section(cx).into_any_element(),
            Section::Own(id) => self.render_own_section(id, cx).into_any_element(),
        });
        self.sidebar_build.set((Some(section), start.elapsed().as_micros() as u64));
        let reveal = self.list_reveal();
        let width = self.slides.sidebar;
        div()
            .id("bar")
            .w(px(width))
            // Min and max too: the layout first sizes a flex item by its content, ignoring `w`. Text
            // measured then with no width is never cut, and `truncate` shows no ellipsis.
            .min_w(px(width))
            .max_w(px(width))
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::RAISED))
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            // Clicking ottospace's own UI hands the live pane back to its stream.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.dispatch(Action::Leave, this.input, window, cx);
                }),
            )
            .child(header)
            .children(
                (section == Section::Tasks && self.tasks_switch_under())
                    .then(|| div().flex_none().flex().pt_2().text_xs().child(self.tasks_view_switch(cx))),
            )
            .child(body)
            .children(reveal)
    }

    /// After a key moved list mode's selection: once its row is laid out, the list scrolled just
    /// enough to show it (`ottospace_core::list::reveal`). After the list, so its rows have noted where they are.
    fn list_reveal(&self) -> Option<impl IntoElement> {
        let (pending, focus, handle) = (self.reveal_pending.clone(), self.list_focus.clone(), self.list_scroll.clone());
        let ask = move |_, window: &mut Window, _: &mut App| {
            pending.set(false);
            let Some(row) = focus.get() else { return };
            let (view, offset) = (handle.bounds(), handle.offset());
            let scroll = -f32::from(offset.y);
            let top = f32::from(row.top() - view.top()) + scroll;
            // The list's padding kept round the row: the first row shows the list's top, the last
            // clears the edge's fade.
            // 1: a row's border lies outside its probe.
            let pad = theme::SPACE_2 + 1.;
            let room = (top - pad, top + f32::from(row.size.height) + pad);
            let most = f32::from(handle.max_offset().height);
            let to = ottospace_core::list::reveal(scroll, f32::from(view.size.height), room).clamp(0., most.max(0.));
            if to != scroll {
                handle.set_offset(point(offset.x, px(-to)));
                window.request_animation_frame();
            }
        };
        self.reveal_pending.get().then(|| canvas(ask, |_, _, _, _| {}).absolute().size_0())
    }

    /// What names `pane` where a word must (a drag's chip, a pane tab): its title, else its kind's.
    pub(crate) fn pane_label(&self, pane: &Pane) -> SharedString {
        label_of(&pane.kind, self.pane_title(pane))
    }

    /// The sidebar's edge dragged to `x` in the window: its width reaches from the rail to there.
    fn sidebar_edge_moved(&mut self, x: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Action::SidebarResize { width: x - RAIL }, self.input, window, cx);
    }

    /// Page `page`'s file, checked as the report's ▤ checks it, once a page.
    fn page_path(&self, page: &ottospace_core::model::web::Page) -> Option<std::path::PathBuf> {
        // A file's page has its path: checked as `open_file` checks it, nothing kept.
        if let ottospace_core::model::web::Page::File { path } | ottospace_core::model::web::Page::Sealed { path } =
            page
        {
            return viewer::open_refusal(path).is_none().then(|| std::path::PathBuf::from(path));
        }
        // Its steps: gone with the task's audit, so never kept.
        if let ottospace_core::model::web::Page::Steps { task } = page {
            return self.steps_file(*task).filter(|file| file.is_file());
        }
        // Its flag off, an app closes.
        // So does one that is a link now.
        if matches!(page, ottospace_core::model::web::Page::App { id } if !self.model.applets.on || self.applet_linked(id))
        {
            return None;
        }
        if let Some(found) = self.page_paths.borrow().get(page) {
            return found.clone();
        }
        let path = match page {
            ottospace_core::model::web::Page::Report { task } => {
                let run = self.model.tasks.get(*task);
                run.and_then(|run| routines::report_path(run, ottospace_core::routines::Report::Html))
            }
            ottospace_core::model::web::Page::App { id } => self.applet_page(id),
            ottospace_core::model::web::Page::File { .. }
            | ottospace_core::model::web::Page::Steps { .. }
            | ottospace_core::model::web::Page::Sealed { .. }
            | ottospace_core::model::web::Page::Desktop { .. } => None,
        };
        // Only a file found is kept: one written later is found then. Kept, it stays its page's while an
        // editor puts a new one in its place.
        if path.is_some() {
            self.page_paths.borrow_mut().insert(page.clone(), path.clone());
        }
        path
    }

    /// A pane's header text: a terminal's directory and program, an app's window title, nothing
    /// for an empty pane, `Slot · Zoom` for a slot that waits.
    fn pane_title(&self, pane: &Pane) -> String {
        match &pane.kind {
            Kind::Empty => String::new(),
            Kind::Slot { name, .. } => format!("Slot · {name}"),
            // One on a machine says so: `~` would read as this Mac's.
            Kind::Terminal => match self.model.shell_title(pane.id) {
                Some(machine) => machine,
                None => self.titles.get(&pane.id).cloned().unwrap_or_default(),
            },
            // A window with no title says whose it is.
            Kind::App { title, name, .. } if title.is_empty() => name.clone(),
            Kind::App { title, .. } => title.clone(),
            // A diff view says so: `main.rs · diff`, or `main.rs · no change` showing the file.
            Kind::File { path } if self.model.viewer(pane.id).is_some_and(|view| view.diff) => {
                let same =
                    self.model.viewer(pane.id).is_some_and(|view| view.read == ottospace_core::viewer::Read::NoChange);
                let space = self.viewers.get(&pane.id).and_then(viewer::FileView::space_said);
                let said = match (same, space) {
                    // With no other change: what is hidden is all there is.
                    (true, Some(space)) => format!("{space}, no others"),
                    (true, None) => "no change".into(),
                    (false, Some(space)) => format!("diff · {space}"),
                    (false, None) => "diff".into(),
                };
                let moved = self.model.viewer(pane.id).map_or(&[][..], |view| view.moved());
                let moved = match ottospace_core::moves::count(moved) {
                    0 => String::new(),
                    1 => " · 1 line moved".into(),
                    n => format!(" · {n} lines moved"),
                };
                format!("{} · {said}{moved}", viewer::name_and_dir(path).0)
            }
            // Unsaved changes: a dot after its name.
            Kind::File { path } if self.model.viewer(pane.id).is_some_and(|view| view.dirty) => {
                format!("{} ●", viewer::name_and_dir(path).0)
            }
            Kind::File { path } => viewer::name_and_dir(path).0,
            Kind::Explorer { root } => viewer::name_and_dir(root).0,
            Kind::Review { root } => format!("Review · {}", viewer::name_and_dir(root).0),
            // The host alone (`example.com`): titles are in the state, and a URL may carry a token.
            // A local file: its name, as a viewer's (`index.html`).
            Kind::Web { url, .. } => ottospace_core::model::web::file_name(url).unwrap_or_else(|| {
                url.split("://").nth(1).and_then(|rest| rest.split(['/', '?', '#']).next()).unwrap_or("").into()
            }),
            Kind::WebTools { .. } => "DevTools".into(),
            Kind::Page { page } => self.model.page_title(page),
            Kind::Conversation { subject } => self.model.row_named(subject),
            Kind::Inspector { .. } => "Inspector".into(),
            // `City · app`: its tab's checkout.
            Kind::City => {
                let folder = self.model.empty_folder(ottospace_core::model::city::At::Pane(pane.id));
                folder.map_or_else(|| "City".into(), |dir| format!("City · {}", viewer::name_and_dir(dir).0))
            }
        }
    }

    /// Reads each terminal's directory and program for its header; redraws if one changed.
    /// Only the drawn panes' are read again; others keep their last, so a tab comes back titled.
    fn read_titles(&mut self, cx: &mut Context<Self>) {
        let home = std::env::var("HOME").ok();
        let drawn = self.model.seen_panes();
        let titles: HashMap<PaneId, String> = self
            .terminals
            .iter()
            .filter_map(|(id, t)| match drawn.contains(id) {
                true => {
                    Some((*id, terminal_title(t.cwd().as_deref(), t.foreground_command().as_deref(), home.as_deref())))
                }
                false => Some((*id, self.titles.get(id)?.clone())),
            })
            .collect();
        if titles != self.titles {
            self.titles = titles;
            cx.notify();
        }
    }

    /// Lists the apps that can be hosted now, and reads the icon of each one not seen before.
    fn refresh_apps(&mut self) {
        let before: Vec<String> = self.apps.iter().map(|app| app.name.clone()).collect();
        self.apps = running_apps(self.hosting, self.host_only);
        let running: Vec<String> = self.apps.iter().map(|app| app.name.clone()).collect();
        self.tell_installed();
        // An app that quit loses its icon: a later app of the same name may have another.
        self.icons.retain(|name, _| running.contains(name) || !before.contains(name));
        for app in &self.apps {
            if !self.icons.contains_key(&app.name)
                && let Some(png) = icon::png(app.pid, ICON_PIXELS)
            {
                let image = Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png));
                self.icons.insert(app.name.clone(), image);
            }
        }
    }

    /// An app's icon, or an empty box of the same size so names stay in line.
    fn app_icon(&self, name: &str) -> AnyElement {
        let side = px(ICON_POINTS);
        match self.icons.get(name) {
            Some(icon) => img(icon.clone()).size(side).flex_none().into_any_element(),
            None => div().size(side).flex_none().into_any_element(),
        }
    }

    /// The row after a routine's last shown run: `ci · and 3 more`, or once unfolded `ci · show five`.
    /// A click (list mode's ↵) unfolds or folds them in place.
    pub(crate) fn run_fold_row(&self, fold: &RunFold, selected: bool, cx: &mut Context<Self>) -> AnyElement {
        let said = if fold.open { "show five".to_string() } else { format!("and {} more", fold.more) };
        let name = fold.routine.clone();
        list_row(ElementId::Name(format!("run-fold:{name}").into()), selected)
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(div().flex_none().size(px(8.)).child(ui::fold_mark(fold.open).size_full()))
            .child(cut_text(format!("{} · {said}", ottospace_core::routines::shown(&name))).flex_1())
            .child(self.controls.mark(format!("run-fold:{name}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::RoutineFold { name: name.clone() }, this.input, window, cx);
                cx.notify();
            }))
            .into_any_element()
    }

    /// A click on a button of a task's row, by the button's name: `task-snooze` (its menu), `task-dismiss`
    /// (Done, or Cancel on one never started) or `task-clear` (a done task's, as Done). Each offers to be undone.
    pub(crate) fn click_row_button(&mut self, button: &str, id: TaskId, window: &Window, cx: &mut Context<Self>) {
        let action = match button {
            // Its menu of times (1 hour, tomorrow), which count from now.
            "task-snooze" => {
                self.tick_now();
                return self.open_row_menu(MenuOf::RowSnooze(id), false, window, cx);
            }
            "task-dismiss" | "task-clear" => Action::RowDismiss { id },
            _ => return,
        };
        self.dispatch(action, self.input, window, cx);
        cx.notify();
    }

    /// The line a section shows after a move that can be taken back: "Dismissed · Undo". The
    /// caller says what a click on it does.
    pub(crate) fn undo_line(&self, id: &'static str, what: &'static str) -> Stateful<Div> {
        div()
            .id(id)
            .relative()
            .child(self.controls.mark(id))
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .gap_1p5()
            .rounded_md()
            .bg(rgb(theme::SELECTED))
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .cursor_pointer()
            .child(what)
            .child("·")
            .child(div().text_color(rgb(theme::PRIMARY)).child("Undo"))
    }

    /// A click on the notice ("Dismissed · Undo"): what `u` does in list mode.
    pub(crate) fn click_undo(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::TaskUndo, self.input, window, cx);
        cx.notify();
    }

    /// A click on a session's row or on one of its buttons, by the control's name: `session` (its
    /// conversation in the drawer), `session-adopt` (Track: a task is made of it) or `session-hide`.
    pub(crate) fn click_session_control(
        &mut self,
        control: &str,
        runner: String,
        id: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let action = match control {
            // A client's click on the row is the one it always was: the pane, else the row.
            "session" if self.input != Origin::User => Action::SessionClick { runner, id },
            "session" => Action::SessionOpen { runner, id },
            "session-adopt" => Action::SessionAdopt { runner, id },
            "session-hide" => Action::SessionHide { runner, id },
            "session-unhide" => Action::SessionUnhide { runner, id },
            _ => return,
        };
        self.dispatch(action, self.input, window, cx);
        cx.notify();
    }

    /// A heading of the Tasks section, the Sessions one too. `listed`: its place among the list's rows.
    fn heading_row(
        &self,
        heading: Heading,
        count: usize,
        collapsed: bool,
        listed: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let control = format!("task-heading:{}", heading_name(heading));
        let name = (heading.title().to_string(), count);
        self.group_heading(control, (!collapsed, listed), name, None, Action::ToggleGroup { heading }, cx)
            .when(heading == Heading::NeedsYou, |d| d.text_color(rgb(theme::task(Group::NeedsYou))))
    }

    /// The Elsewhere group: agent sessions found for the listed repositories that are no
    /// task's, those in its range. Empty when none is listed. `listed`: how many rows of the list
    /// come before; the heading and each session are rows, as list mode walks them.
    fn render_sessions(&self, mut listed: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let bar = self.model.sessions_bar();
        if bar.total == 0 {
            return Vec::new();
        }
        // Its count is of those in range (7 days unless the settings say otherwise).
        let heading = self.heading_row(Heading::Sessions, bar.count, bar.collapsed, listed, cx);
        let total = SharedString::from(format!("{} in all", bar.total));
        let heading = heading.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(total.clone()))));
        let mut rows = vec![heading.into_any_element()];
        listed += 1;
        let mut group = Vec::new();
        for row in &bar.rows {
            group.push(self.session_row(row, None, self.model.list == Some(listed), cx));
            listed += 1;
        }
        rows.extend(well(group, 0.));
        rows
    }

    /// "2 hidden · Show" under the Tasks section while hidden terminal sessions run (`terminal_tasks`):
    /// a click lists them, marked, and "Hide" folds them away again.
    fn hidden_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hidden = self.model.hidden_live();
        let peek = self.model.hidden_peek;
        let line = div()
            .id("sessions-hidden")
            .mt_1()
            .px_2()
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .cursor_pointer()
            .hover(|s| s.text_color(rgb(theme::TEXT)))
            .child(format!("{} hidden · {}", hidden.len(), if peek { "Hide" } else { "Show" }))
            .relative()
            .child(self.controls.mark("sessions-hidden"))
            .on_click(cx.listener(|this, _, window, cx| this.click_hidden_line(window, cx)));
        // Cards are drawn in the State view alone: a look elsewhere would show nothing.
        let state = self.model.tasks_shown() == ottospace_core::model::TasksView::State;
        (state && !hidden.is_empty()).then(|| line.into_any_element())
    }

    /// The "N hidden" line: a look, not an un-hide. Show lists them, marked; Hide folds them away.
    pub(crate) fn click_hidden_line(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.dispatch(Action::HiddenPeek { on: !self.model.hidden_peek }, self.input, window, cx);
        cx.notify();
    }

    /// A session's row, one line: a dot (lit while it is active), its title (`Row::title`) and its
    /// runner. The rest is in its hover card. Hover (or list mode's selection) shows Track and Hide.
    /// A card (a terminal session listed with the tasks) offers Take over once it ended, and Hide;
    /// an ended one is dim.
    fn session_row(
        &self,
        row: &ottospace_core::sessions::Row,
        card: Option<&ottospace_core::sessions::Card>,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = format!("{}:{}", row.runner, row.id);
        let button = |name: &'static str, label: &'static str, tip: &'static str| {
            let (runner, id) = (row.runner.clone(), row.id.clone());
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.click_session_control(name, runner.clone(), id.clone(), window, cx)
            };
            self.word(format!("{name}:{key}"), (label, tip), click, cx)
        };
        // A click on the row opens it: no Open word.
        let take = match card {
            None => Some(("Track", "Track as a task")),
            Some(card) => card.take_over.then_some(("Take over", "Track as a task and go on with it here")),
        };
        // A hidden card, shown by the user's look: Unhide brings it back for good; nothing else.
        let hidden = card.is_some_and(|card| card.hidden);
        let actions = words::words("session-row", selected).top(px(3.5));
        let actions = match hidden {
            true => actions.child(button("session-unhide", "Unhide", "List it again")),
            false => actions.children(take.map(|(label, tip)| button("session-adopt", label, tip))).child(button(
                "session-hide",
                "Hide",
                "Until it asks again",
            )),
        };
        let ended = card.is_some_and(|card| card.state == ottospace_core::sessions::CardState::Ended || card.hidden);
        let color = match (row.waits_for, row.active) {
            (Some(_), _) => theme::task(Group::NeedsYou),
            (None, true) => theme::task(Group::Running),
            (None, false) => theme::BORDER_STRONG,
        };
        let (runner, id, card) = (row.runner.clone(), row.id.clone(), row.clone());
        sidebar_row(ElementId::Name(format!("session:{key}").into()), selected)
            .group("session-row")
            .when(ended, |row| row.opacity(0.55))
            .child(home::dot(color))
            // The title may be text a model wrote: drawn as it is, on one line.
            .child(cut_text(row.title().to_string()).flex_1())
            .child(row_meta(row.runner.clone()))
            .child(actions)
            .child(self.controls.mark(format!("session:{key}")))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| progress::SessionCard(card.clone()))))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.click_session_control("session", runner.clone(), id.clone(), window, cx);
            }))
            .into_any_element()
    }

    /// The Tasks section: what needs the user, the other tasks with tabs open, then the rest of
    /// the inbox under its headings. A click on a row shows the task's tabs; a click on a heading
    /// folds it. After a snooze, hold or dismiss by mouse, a line at the top offers to undo it.
    fn render_tasks(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut listed = 0; // rows of the list so far: a heading is one, as list mode walks them
        use ottospace_core::model::TasksView;
        let by_state = self.model.tasks_shown() == TasksView::State;
        match self.model.tasks_shown() {
            TasksView::State => {}
            TasksView::Project => {
                rows = self.render_projects(self.model.project_groups(now_ms()), false, &mut listed, cx)
            }
            TasksView::Machine => {
                rows = self.render_projects(self.model.machine_groups(now_ms()), true, &mut listed, cx)
            }
        }
        for section in self.model.task_sections(now_ms()).into_iter().filter(|_| by_state) {
            rows.push(
                self.heading_row(section.heading, section.count, section.collapsed, listed, cx).into_any_element(),
            );
            listed += 1;
            let mut group = Vec::new();
            for mut row in section.rows {
                let fold = row.fold.take();
                group.push(self.task_row(row, listed, 0, cx));
                listed += 1;
                if let Some(fold) = &fold {
                    group.push(self.run_fold_row(fold, self.model.list == Some(listed), cx));
                    listed += 1;
                }
            }
            // The terminal sessions under it, after its tasks (`terminal_tasks`).
            for card in &section.cards {
                group.push(self.session_row(&card.row, Some(card), self.model.list == Some(listed), cx));
                listed += 1;
            }
            rows.extend(well(group, 0.));
        }
        // Nothing listed: say so, with the button that files a task.
        let empty = rows.is_empty().then(|| {
            let title = if self.model.tasks.list.is_empty() { "No tasks yet" } else { "Nothing in the inbox" };
            let plus = svg().path("icons/plus.svg").size(px(14.)).text_color(rgb(theme::TEXT));
            let new = list_button("task-new", false)
                .py_1p5()
                .child(plus)
                .child(div().flex_1().child("New task"))
                .child(div().text_xs().text_color(rgb(theme::MUTED)).child("⌘N"))
                .relative()
                .child(self.controls.mark_key("task-new", Some(Shortcut::Drawn)))
                .on_click(cx.listener(|this, _, window, cx| this.new_task(window, cx)));
            div().flex().flex_col().gap_2().child(div().px_2().pt_1().text_sm().child(title)).child(new)
        });
        let notice = self.task_undo_line(cx);
        let sessions = self.render_sessions(listed, cx);
        let hidden = self.hidden_line(cx);
        let list = div().id("tasks").flex_1().flex().flex_col().p_2().overflow_y_scroll();
        let list = list.track_scroll(&self.list_scroll).children(notice).children(empty).children(rows);
        let list =
            self.bars.tracked("tasks", list.children(sessions).children(hidden), &self.list_scroll, theme::RAISED);
        // The footer stays under the list as it scrolls.
        let footer = (!self.model.tasks.list.is_empty()).then(|| self.render_today());
        div().flex_1().min_h_0().flex().flex_col().child(list).children(footer)
    }

    /// A task's row: its badge (where it works, `task_glyph`) with the state dot, title (its priority before it unless P3) and one fact
    /// at the right (its pull request's mark, else an age); while its agent works, a muted line of what it does. The rest is in its hover
    /// card. Hover (or list mode's selection) shows Snooze and Done; on a done task, Clear.
    fn task_row(&self, row: TaskRow, at: usize, depth: usize, cx: &Context<Self>) -> AnyElement {
        // Reserve the title and each detail line, including offscreen pending cards.
        let lines = usize::from(row.thinking.is_some() || row.live.is_some())
            + row.pending.len()
            + usize::from(row.more > 0)
            + usize::from(row.opened)
            + usize::from(row.needs);
        self.virtual_row(Some(at), None, ROW + TASK_LINE * lines as f32, cx, move |this, cx| {
            let task = this.model.tasks.get(row.id).expect("task listed this frame");
            ui::nested(this.task_row_body(task, &row, this.model.list == Some(at), cx), depth)
        })
    }

    fn task_row_body(&self, task: &Task, row: &TaskRow, selected: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = task.id;
        // Its pull request's mark, at its right: the words sit left of it, so it stays there to click.
        let at = row.pr.and_then(|_| self.model.task_worktree(id)).map(String::from);
        let pr = at.and_then(|path| self.pr_marker(&format!("task-pr:{id}"), &path, false, cx));
        let room = pr.as_ref().map_or(6., |(_, width)| width + 14.);
        // Words, as on a session's row: the icons said too little.
        let button = |name: &'static str, label: &'static str, tip: &'static str| {
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.click_row_button(name, id, window, cx)
            };
            self.word(format!("{name}:{id}"), (label, tip), click, cx)
        };
        // Over the end of the title line, on the row's own colour: hidden, they take no room from it.
        // No Start or Show: a click on the row opens its conversation. Hold is `h` in list mode.
        // Shown while its Snooze menu is open, under it.
        let snoozing = self.model.row_menu_of() == Some(&MenuOf::RowSnooze(id));
        let actions = words::words("task-row", selected || snoozing).top(px(3.5)).right(px(room)).children(
            row.group.row_actions().iter().map(|action| match action {
                RowAction::Snooze => button("task-snooze", "Snooze ▾", "For a time · S: 1 hour"),
                RowAction::Dismiss if self.model.cancels(id) => {
                    button("task-dismiss", "Cancel", "Off the list, never started · X")
                }
                RowAction::Dismiss => button("task-dismiss", "Done", "Out of the inbox · X"),
                RowAction::Clear => button("task-clear", "Clear", "Off the list · X"),
            }),
        );
        // The task on show: a bar at the row's edge, and its title in bold.
        let bar = div().absolute().left(px(-1.)).top(px(5.)).bottom(px(5.)).w(px(3.)).rounded_full();
        let muted = || div().text_xs().text_color(rgb(theme::MUTED));
        let renaming = matches!(&self.model.inline_input, Some(InlineInput::Task { task, .. }) if *task == id);
        sidebar_row(("task", id as usize), selected)
            .group("task-row")
            // A second line while its agent works: the first stays where a one-line row has it.
            .items_start()
            .py(px(3.))
            .children(row.current.then(|| bar.bg(rgb(theme::PRIMARY))))
            .child(div().h(px(20.)).flex().items_center().child(self.task_glyph(task, row, 18.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(20.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(row.current, |d| d.font_weight(FontWeight::SEMIBOLD))
                            // Its name being typed (Rename on its menu): the field in its title's place.
                            .when(renaming, |d| {
                                let field = div().flex().flex_1().min_w_0().text_color(rgb(theme::MARK));
                                d.child(field.child(self.render_field("name", cx)))
                            })
                            .when(!renaming, |d| d.children(task_title_cells(task, self.model.briefing().names)))
                            .children(row.worktree.clone().map(|name| muted().flex_none().child(name)))
                            // The machine it is on; none: this Mac. A long name is cut before the title is.
                            .children(row.machine.clone().map(|name| {
                                cut_text(name).max_w(relative(0.35)).text_xs().text_color(rgb(theme::MUTED))
                            }))
                            // Its builds run slower now, or at full speed by the user's push.
                            .children(row.pace.map(|pace| muted().flex_none().child(pace.word())))
                            .children(row.fact.clone().map(|fact| muted().flex_none().child(fact)))
                            .children(pr.map(|(marker, _)| marker.flex_none())),
                    )
                    .children(
                        self.task_live(row).map(|(live, next)| {
                            muted().relative().h(px(TASK_LINE)).truncate().child(live).children(next)
                        }),
                    )
                    .children(self.task_pending(id, row, cx))
                    // Its agent opened a file or page in its workspace while another was on show.
                    .children(row.opened.then(|| {
                        div()
                            .text_xs()
                            .text_color(rgb(theme::PRIMARY))
                            .h(px(TASK_LINE))
                            .child("Opened a pane in its workspace")
                    }))
                    // What its agent's last reply needs, summarized: the agent's words, drawn only.
                    .children(
                        self.model
                            .needs_line(id)
                            .map(|line| muted().h(px(TASK_LINE)).truncate().child(line.to_string())),
                    ),
            )
            // Its own Snooze menu anchors on its Snooze ▾: the words stay while it is open.
            .when(self.model.task_hover() || snoozing, |row| row.child(actions))
            .when(self.model.task_hover(), |row| {
                row.when_some(progress::card_tip(self, id), |row, tip| row.tooltip(tip))
            })
            .child(self.controls.mark(format!("task:{id}")))
            // A right click: its menu at the pointer (Rename).
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_row_menu_at(MenuOf::Row(ottospace_core::list::ListRow::Task(id)), e.position, window, cx);
                }),
            )
            // A click in the field being typed places its caret, never opens the task.
            .when(!renaming, |row| row.on_click(open_task(id, cx)))
    }

    /// A task's working line under its row: what its session does, else the verb of its turn;
    /// swept while it runs (`ui::shimmer`).
    fn task_live(&self, row: &TaskRow) -> Option<(gpui::StyledText, Option<AnyElement>)> {
        let calm = dial::calm();
        let text = match row.thinking {
            Some(since) => ottospace_core::working::verb(since, now_ms(), calm).to_string(),
            None => row.live.clone()?,
        };
        let (phase, next) = self.sweep.now(calm || !row.shimmer).unzip();
        Some((ui::shimmer(text, phase), next))
    }

    /// A task's waiting cards, a line each under its row (`TaskRow::pending`): a question on
    /// show and how far in, or what a permission would run; then `+N more`. The words are the
    /// agent's: drawn here, never in the state. A click opens its conversation on the card with
    /// the keyboard in it (`TaskCard`, the user's alone); nothing is answered from the list.
    fn task_pending(&self, id: TaskId, row: &TaskRow, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let cards = self.model.chat(&ottospace_core::talk::Subject::Task(id)).map(|chat| &chat.transcript.cards);
        let mut lines = Vec::new();
        for (at, (pending, card)) in row.pending.iter().zip(cards.into_iter().flatten()).enumerate() {
            let (glyph, words, count) = match (pending, card.ask.as_ref()) {
                (Pending::Question { shown, of }, Some(form)) => {
                    let text =
                        form.questions.get(shown.saturating_sub(1)).map(|q| q.question.text()).unwrap_or_default();
                    let count = (*of > 1).then(|| format!("{shown} of {of}"));
                    ("?", conversation::asked(text), count)
                }
                _ => ("⚠", card.wants(), None),
            };
            // One line; spaces inside kept as they are: `rm 'a  b'` names that file.
            let words = words.replace(['\n', '\r', '\t'], " ");
            lines.push(self.pending_line(id, at, Some(card.ticket), glyph, words, count, cx));
        }
        if row.more > 0 {
            lines.push(self.pending_line(id, PENDING_LINES, None, "", format!("+{} more", row.more), None, cx));
        }
        lines
    }

    #[allow(clippy::too_many_arguments)] // a line's place, its card and its three parts.
    fn pending_line(
        &self,
        id: TaskId,
        at: usize,
        ticket: Option<u64>,
        glyph: &'static str,
        words: String,
        count: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = || div().text_xs().text_color(rgb(theme::MUTED));
        div()
            .id(ElementId::Name(format!("task-pending:{id}:{at}").into()))
            .relative()
            .h(px(TASK_LINE))
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .rounded_sm()
            .cursor_pointer()
            .text_xs()
            .hover(|s| s.bg(rgb(theme::SELECTED)))
            .children((!glyph.is_empty()).then(|| div().flex_none().text_color(rgb(theme::NEEDS_YOU)).child(glyph)))
            .child(div().flex_1().min_w_0().truncate().text_color(rgb(theme::TEXT)).child(words))
            .children(count.map(|count| muted().flex_none().child(count)))
            .child(self.controls.mark(format!("task-pending:{id}:{at}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                // The card, first and with the keyboard: the user's alone (the core refuses a client's).
                this.dispatch(Action::TaskCard { id, ticket }, this.input, window, cx);
                cx.stop_propagation();
                cx.notify();
            }))
            .into_any_element()
    }

    /// Repositories, each with its worktrees under it. A click opens a terminal there: it fills
    /// the focused pane if that is empty, else splits it (right, or down with shift).
    fn render_repos(&self, looks: &Looks, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // One checkout, on one line: its dot (what happens there), its branch, cut short before
        // the marks at its end; the path is in the tooltip.
        let pulsing = Rc::new(Cell::new(false));
        let row = move |this: &Self,
                        index: usize,
                        at: usize,
                        (checkout, look): (Checkout, Look),
                        pulsing: &Cell<bool>,
                        cx: &mut Context<Self>| {
            let selected = this.model.list == Some(at);
            // The task working there: its badge; a click selects it, and a word opens a terminal anyway.
            let Look { task, dot, done } = look;
            let terminal = task.map(|_| {
                let path = checkout.path.clone();
                let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                    this.dispatch(Action::OpenRepo { path: path.clone(), axis: Axis::Right }, this.input, window, cx);
                };
                let tip = ("Terminal", "A terminal here, in Workspace");
                words::words("repo-row", selected).child(this.word(
                    format!("repo-terminal:{}", checkout.path),
                    tip,
                    click,
                    cx,
                ))
            });
            // Its state is the dot's to say: the badge has none, and is the dot's task if it has one.
            let badge = dot.task.or(task).and_then(|id| this.task_badge_plain(id, 16.));
            // Ready to delete: × in the dot's place, so no pulse.
            let pulse = dot.pulse.is_some() && !done && !pulsing.replace(true);
            if pulse {
                this.repo_pulse_frames.set(this.repo_pulse_frames.get() + 1);
            }
            // At its end, in this order: the pull request's mark, the task's badge. The words sit
            // left of them, so the pull request stays there to click.
            let badge_room = if badge.is_some() { 24. } else { 0. };
            // The badge's PR icon is the mark's: the mark keeps only its number and sign.
            let pr = this
                .pr_marker("repo-pr", &checkout.path, badge.is_none(), cx)
                .or_else(|| this.merged_marker("repo-pr", &checkout.path, cx));
            let pr_room = pr.as_ref().map_or(0., |(_, width)| width + 8.);
            let room = 8. + badge_room + pr_room;
            // The repository's own folder says so, where a pull request would be; a worktree
            // ready to delete, `done` (it has no open pull request).
            let default = (checkout.default && pr.is_none()).then(|| row_meta("default"));
            let finished = done.then(|| row_meta("done"));
            let tip = match (checkout.default, done) {
                (true, _) => format!("{} · the repository's own folder", checkout.path),
                (false, true) => format!("{} · its tasks are done, nothing left to merge", checkout.path),
                (false, false) => checkout.path.clone(),
            };
            // Done with: × in the dot's place asks to delete it (the question, as the menu's).
            let lead = match done {
                true => this.repo_delete(&checkout.path, cx).into_any_element(),
                false => this.activity_dot(dot).into_any_element(),
            };
            sidebar_row(("repo", index), selected)
                .group("repo-row")
                .child(lead)
                .child(cut_text(checkout.branch).flex_1())
                .children(default)
                .children(finished)
                .children(pr.map(|(marker, _)| marker.flex_none()))
                .children(badge.map(|badge| badge.flex_none()))
                .children(terminal.map(|words| words.top(px(3.5)).right(px(room - 2.))))
                .when(pulse, |d| {
                    d.child(canvas(|_, _, _| {}, |_, _, w, _| w.request_animation_frame()).absolute().size_0())
                })
                .child(this.controls.mark(format!("repo:{}", checkout.path)))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
                // A right click: the row's menu at the pointer (a linked worktree's: Delete worktree…).
                .on_mouse_down(MouseButton::Right, {
                    let row = ottospace_core::list::ListRow::Repo(checkout.path.clone());
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        // Where each shell is now: a worktree a terminal is in is not deleted.
                        this.tell_terminals();
                        this.open_row_menu_at(row.clone().into(), e.position, window, cx);
                    })
                })
                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                    let axis = if e.modifiers().shift { Axis::Down } else { Axis::Right };
                    this.dispatch(Action::RepoClick { path: checkout.path.clone(), axis }, this.input, window, cx);
                }))
        };
        // Each repository's name (a list row of its own), then its checkouts unless folded: its
        // own folder first. A group's folder over its repositories, drawn while it is unfolded.
        // `index` counts checkouts, drawn or not; `at` the list's rows.
        let mut items: Vec<AnyElement> = Vec::new();
        let (mut index, mut at) = (0, 0);
        let mut group: Option<String> = None;
        // The repository carried, while the drag lasts, is not drawn, nor its checkouts: a bar above
        // the entry it goes before (after the last: at the list's end) shows where it lands.
        let carried = self.model.reorder().filter(|_| cx.has_active_drag()).and_then(|reorder| match &reorder.item {
            ReorderItem::Repo { path } => Some((path.clone(), reorder.to)),
            _ => None,
        });
        let before =
            carried.as_ref().and_then(|(path, to)| self.repo_entry_paths().into_iter().filter(|p| p != path).nth(*to));
        let line = |path: &str| (before.as_deref() == Some(path)).then(|| reorder::bar(&self.controls, false, false));
        for (n, repo) in self.model.repos.iter().enumerate() {
            let checkouts = repo.checkouts();
            let of = self.model.repo_dirs.group_of(&repo.path).cloned();
            if of.as_ref().map(|dir| &dir.path) != group.as_ref() {
                group = of.as_ref().map(|dir| dir.path.clone());
                if let Some(dir) = &of {
                    items.push(self.repo_group(at, dir, cx).children(line(&dir.path)).into_any_element());
                    at += 1;
                }
            }
            if group.as_ref().is_some_and(|path| !self.model.repos_open.contains(path)) {
                index += checkouts.len();
                continue;
            }
            let folded = self.model.repo_folded(repo);
            if carried.as_ref().is_some_and(|(path, _)| *path == repo.path) {
                at += 1 + if folded { 0 } else { checkouts.len() };
                index += checkouts.len();
                continue;
            }
            let heading = self
                .repo_heading((n, at), repo, (folded, looks.names[n]), checkouts.len(), cx)
                .children(line(&repo.path));
            items.push(heading.into_any_element());
            at += 1;
            let typing =
                matches!(&self.model.inline_input, Some(InlineInput::Worktree { repo: of, .. }) if *of == repo.path);
            if typing {
                let field = self.render_field("Branch (new ones from HEAD)", cx);
                let line = div().flex_none().pl(px(26.)).pr_2().py_0p5().rounded_md().border_1();
                items.push(line.border_color(rgb(theme::MARK)).text_size(px(13.)).child(field).into_any_element());
            }
            let mut group = Vec::new();
            for checkout in checkouts {
                if !folded {
                    let (pulsing, look) = (pulsing.clone(), looks.rows[index]);
                    group.push(self.virtual_row(Some(at), Some(Mark::Checkout(index)), ROW, cx, move |this, cx| {
                        row(this, index, at, (checkout, look), &pulsing, cx)
                    }));
                    at += 1;
                }
                index += 1;
            }
            items.extend(well(group, 0.));
        }
        // The carried one's room, at the list's end (its height holds); after the last entry, the bar on it.
        if carried.is_some() {
            let end = div().relative().flex_none().h(px(self.reorder_room));
            items.push(
                end.children(before.is_none().then(|| reorder::bar(&self.controls, false, false))).into_any_element(),
            );
        }
        // Opt-in: none until the user adds one, by the + here or in the header, or by a drop.
        let empty = self.model.repos.is_empty().then(|| match self.model.repo_dirs.fixed {
            true => div()
                .px_2()
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .child("No repositories in the folders OTTOSPACE_REPOS names.")
                .into_any_element(),
            false => div()
                .flex()
                .flex_col()
                .gap_1()
                // The +'s two items, each a row: no menu to open first.
                .children(
                    [(0, "add", "Add a local folder…"), (1, "clone", "Clone from GitHub…")]
                        .map(|(at, id, label)| self.empty_add(at, format!("repos-empty:{id}"), label, None, cx)),
                )
                .child(div().px_2().text_xs().text_color(rgb(theme::MUTED)).child("Or drop its folder here."))
                .into_any_element(),
        });
        let list = div()
            .id("repos")
            .flex_1()
            .flex()
            .flex_col()
            .p_2()
            .overflow_y_scroll()
            .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::SELECTED)))
            .on_drop(cx.listener(|this, dropped: &gpui::ExternalPaths, window, cx| {
                for path in dropped.paths() {
                    this.add_repo(path, this.input, window, cx);
                }
                cx.notify();
            }))
            // Released over the list: the repository carried lands; anything else is put back.
            .on_drop(cx.listener(|this, dragged: &reorder::DraggedItem, window, cx| match dragged.item {
                ReorderItem::Repo { .. } => this.reorder_released(dragged, window, cx),
                ReorderItem::Space { .. } | ReorderItem::Project { .. } => this.reorder_cancel(window, cx),
            }));
        self.bars.tracked(
            "repos",
            list.track_scroll(&self.list_scroll).children(empty).children(items).children(self.pr_note.map(|note| {
                div().px_2().pt_2().text_xs().text_color(rgb(theme::MUTED)).child(format!("Pull requests: {note}"))
            })),
            &self.list_scroll,
            theme::RAISED,
        )
    }

    /// × in a done worktree's dot's place: Delete worktree…'s question, as the user's.
    fn repo_delete(&self, path: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let (control, path) = (format!("repo-delete:{path}"), path.to_string());
        div()
            .id(ElementId::Name(control.clone().into()))
            .flex_none()
            .w(px(8.))
            .flex()
            .justify_center()
            .text_size(px(12.))
            .text_color(rgb(theme::MUTED))
            .hover(|s| s.text_color(rgb(theme::TEXT)))
            .cursor_pointer()
            .child("×")
            .child(self.controls.mark(control))
            .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("Delete worktree…: its tasks are done".into()))))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                // Where each shell is now: a worktree a terminal is in is not deleted.
                this.tell_terminals();
                this.dispatch(Action::WorktreeDelete { path: path.clone() }, this.input, window, cx);
            }))
    }

    /// A checkout's dot: grey while idle, the task's colour (or a session's) while at work, the
    /// needs-you colour; a commit's pulse is a ring that widens and fades from it.
    fn activity_dot(&self, dot: ottospace_core::model::repo_dots::Dot) -> Div {
        use ottospace_core::model::repo_dots::Activity;
        let colour = match (dot.activity, dot.task.and_then(|id| self.model.tasks.get(id))) {
            (Activity::Idle, _) => theme::BORDER_STRONG,
            (Activity::NeedsYou, _) => theme::task(Group::NeedsYou),
            (Activity::Working, Some(task)) => theme::identity(task.colour),
            (Activity::Working, None) => theme::task(Group::Running),
        };
        let ring = dot.pulse.map(|e| {
            let ring = if dot.activity == Activity::Idle { theme::TEXT } else { colour };
            div()
                .absolute()
                .top(px(-5. * e))
                .left(px(-5. * e))
                .size(px(8. + 10. * e))
                .rounded_full()
                .border_1()
                .border_color(rgb(ring))
                .opacity(1. - e)
        });
        div().relative().flex_none().size(px(8.)).child(home::dot(colour)).children(ring)
    }

    /// The open pull request of the checkout at `path`, as one small mark: the pull request icon
    /// and `#131`, green while open and muted for a draft, then a green tick (ready to merge), an
    /// amber dot (waiting) or a red dot (failing).
    /// Hover: its card; the user's click opens it. Its drawn width, for the row to leave room.
    /// `of`: its control's kind, `repo-pr` on a Repos row, `talk-pr` in the chat's header,
    /// `task-pr:<id>` on a task's row. `iconed`: false where a task's badge beside it draws the icon.
    fn pr_marker(&self, of: &str, path: &str, iconed: bool, cx: &mut Context<Self>) -> Option<(Stateful<Div>, f32)> {
        use ottospace_core::prs::Look;
        let pr = self.model.checkout_pr(path)?;
        let (summary, card) = (pr.summary(), pr.card());
        let number = format!("#{}", summary.number);
        let (sign, color) = match summary.look {
            Look::Ready => (Some("✓"), theme::DONE),
            Look::Pending => (Some("●"), theme::WARNING),
            Look::Failing => (Some("●"), theme::ERROR),
            Look::Draft | Look::Open => (None, theme::MUTED),
        };
        let width = 7. * number.len() as f32 + if sign.is_some() { 12. } else { 0. } + if iconed { 16. } else { 4. };
        let state = if summary.draft { theme::MUTED } else { theme::DONE };
        let icon = svg().path("icons/pull-request.svg").size(px(12.)).flex_none().text_color(rgb(state));
        let icon = iconed.then_some(icon);
        let path = path.to_string();
        let marker = div()
            .id(ElementId::Name(format!("{of}:{path}").into()))
            .flex()
            .items_center()
            .gap_1()
            .px_0p5()
            .rounded_sm()
            .text_xs()
            .line_height(px(17.))
            .text_color(rgb(state))
            .hover(|s| s.bg(rgb(theme::BORDER_STRONG)))
            .children(icon)
            .child(number)
            .children(sign.map(|sign| div().text_size(px(9.)).text_color(rgb(color)).child(sign)))
            .child(self.controls.mark(format!("{of}:{path}")))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| progress::PrCard(card.clone(), color))))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                cx.stop_propagation(); // not a click on the row
                let browser = e.modifiers().platform;
                this.dispatch(Action::PrOpen { path: path.clone(), browser }, this.input, window, cx);
            }));
        Some((marker, width))
    }

    /// A worktree's merged pull request (`checkout_merged`): the merge icon and `#N` in violet; a
    /// click opens it, its hover lists all of the branch's. e.g. a kept worktree whose #721 merged.
    /// `of`: its control's kind, as `pr_marker`'s (`repo-pr`, `top-pr`, `talk-pr`).
    fn merged_marker(&self, of: &str, path: &str, cx: &mut Context<Self>) -> Option<(Stateful<Div>, f32)> {
        let number = format!("#{}", self.model.checkout_merged(path)?.number);
        let width = 7. * number.len() as f32 + 16.;
        let tip = self.model.checkout_history(path).join("\n");
        let path = path.to_string();
        let marker = div()
            .id(ElementId::Name(format!("{of}:{path}").into()))
            .flex()
            .items_center()
            .gap_1()
            .px_0p5()
            .rounded_sm()
            .text_xs()
            .line_height(px(17.))
            .text_color(rgb(theme::MERGED))
            .hover(|s| s.bg(rgb(theme::BORDER_STRONG)))
            .child(svg().path("icons/merged.svg").size(px(12.)).flex_none().text_color(rgb(theme::MERGED)))
            .child(number)
            .child(self.controls.mark(format!("{of}:{path}")))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                cx.stop_propagation(); // not a click on the row
                let browser = e.modifiers().platform;
                this.dispatch(Action::PrOpen { path: path.clone(), browser }, this.input, window, cx);
            }));
        Some((marker, width))
    }

    /// A group's folder (an entry of the old settings that holds repositories): a chevron that
    /// folds them, its name as the settings write it, how many; under the pointer, the trash
    /// (stop listing all of them). `at`: its place among the list's rows.
    fn repo_group(&self, at: usize, dir: &ottospace_core::repos::RepoDir, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = self.model.list == Some(at);
        let open = self.model.repos_open.contains(&dir.path);
        let count = self.model.group_repos(&dir.path).len();
        let path = dir.path.clone();
        let remove = {
            let path = path.clone();
            let click =
                move |this: &mut Self, window: &Window, cx: &mut Context<Self>| this.remove_repo(&path, window, cx);
            let tip = ("icons/trash.svg", "Stop listing this folder's repositories (nothing on disk is touched)");
            self.icon_word(format!("repo-remove:{}", dir.path), tip, click, cx)
        };
        let tip =
            format!("{} · a folder of repositories from your old settings: remove it, add the ones you use", dir.path);
        let name = format!("{}/", dir.text.trim_end_matches('/'));
        ui::section_heading(("repo-group", at), open, name, count, None, ui::State::focus(selected))
            .group("repo-name")
            .when(at > 0, |d| d.mt_1())
            .mb_1()
            .child(words::words("repo-name", selected).top_0().bottom_0().items_center().child(remove))
            .child(self.controls.mark(format!("repo-fold:{path}")))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into()))))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::RepoFold { path: path.clone(), fold: None }, this.input, window, cx);
            }))
    }

    /// A repository's name: a chevron that folds its rows (a click anywhere on the line does),
    /// the name and the number of its checkouts, `2 of 3 running` when its tasks have a limit; → (its own
    /// folder); under the pointer, + (a task), the trash (stop listing it) and ⋯, also a right click: its
    /// menu (a worktree, the limit). `at`: its place among the list's rows.
    fn repo_heading(
        &self,
        (n, at): (usize, usize),
        repo: &Repo,
        (folded, dot): (bool, Option<repo_dots::Dot>),
        count: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = self.model.list == Some(at);
        let path = repo.path.clone();
        let add = {
            let path = path.clone();
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                this.repo_new_task(path.clone(), None, window, cx);
            };
            self.icon_word(format!("repo-add:{}", repo.path), ("icons/plus.svg", "New task in it"), click, cx)
        };
        // Not while `OTTOSPACE_REPOS` names the directories: there is no setting to take it from.
        let remove = (!self.model.repo_dirs.fixed).then(|| {
            let path = path.clone();
            let click =
                move |this: &mut Self, window: &Window, cx: &mut Context<Self>| this.remove_repo(&path, window, cx);
            let tip = ("icons/trash.svg", "Stop listing this repository (nothing on disk is touched)");
            self.icon_word(format!("repo-remove:{}", repo.path), tip, click, cx)
        });
        // Always shown at its end: → goes to its own folder (folded or not), the new-task box open there.
        let go = {
            let path = path.clone();
            let click = move |this: &mut Self, window: &Window, cx: &mut Context<Self>| {
                let axis = if window.modifiers().shift { Axis::Down } else { Axis::Right };
                this.repo_new_task(path.clone(), Some(axis), window, cx);
            };
            let tip = ("icons/go.svg", "New task in its own folder's workspace");
            self.quiet_icon_word(format!("repo-go:{}", repo.path), tip, ("repo-name", selected), click, cx).flex_none()
        };
        // Folded: one dot for its checkouts, none while all are idle.
        let dot = dot.map(|dot| self.activity_dot(dot));
        // Its name drags it to another place: one the settings name as itself.
        let own = self.model.repo_dirs.dirs.iter().any(|dir| dir.path == repo.path) && !self.model.repo_dirs.fixed;
        let dragged = own.then(|| reorder::DraggedItem { item: ReorderItem::Repo { path: path.clone() }, place: 0 });
        let menu = MenuOf::Row(ottospace_core::list::ListRow::RepoHead(path.clone()));
        let dots = self.row_dots(("repo-menu", n), format!("repo-menu:{path}"), menu.clone(), cx);
        // Its menu open, its ⋯ stays drawn: the menu hangs from it, and no path covers it.
        let menu_open = self.model.row_menu_of() == Some(&menu);
        let shown = selected || menu_open;
        let tip = path.clone();
        ui::section_heading(("repo-head", n), !folded, repo.name.clone(), count, dot, ui::State::focus(selected))
            .when_some(dragged, |d, dragged| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, e: &MouseDownEvent, _, _| this.reorder_from = Some(e.position)),
                )
                .on_drag(dragged, |_, _, _, cx| cx.new(|_| gpui::EmptyView))
            })
            .group("repo-name")
            .when(at > 0, |d| d.mt_1())
            .mb_1()
            // Cut before the name is; gives way to the words over it.
            .children(self.model.repo_running(&repo.path).filter(|_| !shown).map(|(runs, most)| {
                let mut said = cut_text(format!("{runs} of {most} running")).text_size(px(theme::TEXT_XS));
                said.style().flex_shrink = Some(1_000.);
                let said = said.pr(px(theme::SPACE_1_5)).text_color(rgb(theme::MUTED));
                said.group_hover("repo-name", |s| s.invisible())
            }))
            .child(go.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
            .child(
                words::words("repo-name", shown)
                    .right(px(28.)) // left of →
                    .top_0()
                    .bottom_0()
                    .items_center()
                    .child(add)
                    .children(remove)
                    .child(dots)
                    // A press on one of them is theirs: an unsteady one must not carry the name.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
            )
            .child(mark(&self.marks, Mark::Repo(n)))
            .when(!menu_open, |d| d.tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone().into())))))
            .child(self.controls.mark(format!("repo-fold:{path}")))
            .on_mouse_down(MouseButton::Right, {
                let menu = menu.clone();
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_row_menu_at(menu.clone(), e.position, window, cx);
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dispatch(Action::RepoFold { path: path.clone(), fold: None }, this.input, window, cx);
            }))
    }

    /// The pane's header is narrow (`HEADER_NARROW`), by its last laid-out width; unmeasured: wide.
    pub(crate) fn header_narrow(&self, pane: PaneId) -> bool {
        self.header_under(pane, HEADER_NARROW)
    }

    pub(crate) fn header_under(&self, pane: PaneId, least: f32) -> bool {
        let width = self.frames.get(&pane).map_or(0., |frame| f32::from(frame.get().size.width));
        width > 1. && width < least
    }

    /// A pane's title in its header. A file pane's (a viewer, a page an agent opened) is a button: its
    /// full path on hover (`~/Desktop/shot.png`), and a click opens its menu (`MenuOf::Title`).
    fn header_title(&self, id: PaneId, title: String, cx: &mut Context<Self>) -> AnyElement {
        let Some(tip) = self.title_tip(id) else { return cut_text(title).into_any_element() };
        let open = self.model.row_menu().is_some_and(|(menu, _)| menu.row == MenuOf::Title(id));
        let control = format!("title:{id}");
        div()
            .id(SharedString::from(control.clone()))
            .min_w_0()
            .cursor_pointer()
            .when(open, |d| d.text_color(rgb(theme::TEXT)).underline())
            .hover(|s| s.underline())
            .child(cut_text(title))
            .child(self.controls.mark(control))
            .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone()))))
            // No press stopped: the header still drags from here; a press that moved is a drag, not a click.
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                if !dragged(e) {
                    this.open_row_menu(MenuOf::Title(id), false, window, cx);
                }
            }))
            .into_any_element()
    }

    /// A file's title between its folders and the parts its line looked at is in, each a list to go from
    /// (`Model::crumbs`). What has no room goes: the folders first, then the outer parts.
    fn header_crumbs(&self, id: PaneId, title: String, cx: &mut Context<Self>) -> AnyElement {
        let crumbs = self.model.crumbs(id);
        let wide = |text: &str| text.chars().count() as f32 * CRUMB_CHAR + 12.;
        let width = self.frames.get(&id).map_or(0., |frame| f32::from(frame.get().size.width));
        // The header's buttons, about: a diff's Before and After go when it is narrow.
        let buttons = match self.model.viewer(id).is_some_and(|view| view.diff) {
            true if width >= HEADER_SIDES => 240.,
            true => 150.,
            false => 80.,
        };
        // A review's box and marks.
        let (marks, each) = self.meter_marks(id);
        let meter = if self.model.review_page(id).is_some() { 60. + marks as f32 * each } else { 0. };
        let mut room = width - buttons - meter - wide(&title);
        let name = self.header_title(id, title, cx);
        let mut fits = |wide: f32| {
            room -= wide;
            room >= 0.
        };
        let parts = crumbs.parts.iter().rev().take_while(|word| fits(wide(word))).count();
        let first = crumbs.parts.len() - parts;
        let dirs = first == 0 && fits(crumbs.dirs.iter().map(|dir| wide(dir)).sum());
        let crumb = |at: usize, word: &str, lists: bool| {
            let row = MenuOf::Crumb(id, at as u16);
            let open = self.model.row_menu_of() == Some(&row);
            let name = SharedString::from(format!("crumb:{id}:{at}"));
            div()
                .id(name.clone())
                .flex_none()
                .relative()
                .text_color(rgb(if open { theme::TEXT } else { theme::MUTED }))
                .child(SharedString::from(word.to_string()))
                .when(lists, |crumb| {
                    crumb
                        .cursor_pointer()
                        .hover(|s| s.text_color(rgb(theme::TEXT)))
                        .child(self.controls.mark(name.to_string()))
                        .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                            if !dragged(e) {
                                this.open_row_menu(row.clone(), false, window, cx);
                            }
                        }))
                })
        };
        let sign = |sign: &'static str| div().flex_none().text_color(rgb(theme::MUTED)).opacity(0.6).child(sign);
        let mut all: Vec<AnyElement> = Vec::new();
        for (at, dir) in crumbs.dirs.iter().enumerate().filter(|_| dirs) {
            all.push(crumb(at, dir, crumbs.lists).into_any_element());
            all.push(sign("/").into_any_element());
        }
        all.push(name);
        for (at, word) in crumbs.parts.iter().enumerate().skip(first) {
            all.push(sign("›").into_any_element());
            all.push(crumb(crumbs.dirs.len() + at, word, true).into_any_element());
        }
        div().flex().min_w_0().items_center().gap(px(5.)).children(all).into_any_element()
    }

    /// A file pane's full path for its title's tooltip, home as `~`. None: no file's pane.
    pub(crate) fn title_tip(&self, id: PaneId) -> Option<SharedString> {
        let home = std::env::var("HOME").ok();
        self.model.title_path(id).map(|(path, _)| ottospace_core::talk::tilde(path, home.as_deref()).into())
    }

    fn render_pane(&self, pane: &Pane, cx: &mut Context<Self>) -> impl IntoElement {
        let id = pane.id;
        let cell = self.cells.get(&id).cloned().unwrap_or_default();
        let frame = self.frames.get(&id).cloned().unwrap_or_default();
        let bar = self.hosted.get(&id).map_or(0.0, |h| h.bar as f32);
        // No kind word: the content says it. An app has its icon, if one was read.
        let title = self.pane_title(pane);
        let icon = match &pane.kind {
            Kind::App { name, .. } => self.icons.get(name).cloned(),
            _ => None,
        };
        // The window kept another size than the pane's: say so. In a narrow header the words
        // give way first: they shrink and are cut with an ellipsis.
        let hint = pane.fit.as_ref().map(|fit| cut_text(fit.label()).text_color(rgb(theme::WARNING)));
        // A retired key in settings.json: flagged here, on the Settings pane, never toasted.
        let flag =
            self.model.settings_flag(id).map(|flag| cut_text(format!("▲ {flag}")).text_color(rgb(theme::WARNING)));
        // And offer to fit the pane to it, unless a fit would move nothing (the hint says why).
        let word = pane.fit.as_ref().filter(|fit| fit.stuck.is_none()).map(|_| {
            div()
                .id(("fit", id))
                .flex_none()
                .cursor_pointer()
                .text_color(rgb(theme::MUTED))
                .hover(|s| s.text_color(rgb(theme::TEXT)))
                .child("fit")
                .child(self.controls.mark(format!("fit:{id}")))
                // The press must not reach the header: an unsteady click would start a drag.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| this.fit_pane(id, window, cx)))
        });
        // A word of the header that does `action`: `on`, lit as what shows now.
        let word_for = |id_of: &'static str, word: &'static str, on: bool, mark: String, action: Action| {
            div()
                .id((id_of, id))
                .flex_none()
                .relative()
                .cursor_pointer()
                .text_color(rgb(if on { theme::TEXT } else { theme::MUTED }))
                .hover(|s| s.text_color(rgb(theme::TEXT)))
                .child(word)
                .child(self.controls.mark(mark))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    drop(this.dispatch(action.clone(), this.input, window, cx));
                }))
        };
        // A viewer's Edit (⌃G): drawn markdown's source in its place, and Preview back; a diff's after
        // beside it; the user's editor on a file no viewer takes. None on a picture, nor on other text
        // typed into in place.
        let turn = match (self.model.viewer_edit_shown(id), self.model.viewer_preview_shown(id)) {
            (true, _) => Some(("Edit", "viewer-edit")),
            (_, true) => Some(("Preview", "viewer-preview")),
            _ => None,
        };
        let edit = turn.map(|(word, mark)| {
            word_for("edit", word, false, format!("{mark}:{id}"), Action::ViewerEdit { pane: Some(id) })
        });
        // A diff's page: the file as it was, or as it is. First to go where the header has no room.
        let sides = self
            .model
            .viewer(id)
            .filter(|view| {
                matches!(view.read, ottospace_core::viewer::Read::Diff { .. }) && !self.header_under(id, HEADER_SIDES)
            })
            .map(|view| {
                let side = |word: &'static str, before: bool| {
                    let mark = format!("diff-{}:{id}", if before { "before" } else { "after" });
                    word_for(word, word, view.before == before, mark, Action::DiffSide { pane: id, before })
                };
                div().flex().flex_none().gap(px(6.)).child(side("Before", true)).child(side("After", false))
            });
        // A review's: whether its file is read, and which of its changes were seen.
        let meter = self.review_meter(id, cx);
        // A diff's unchanged lines folded, all of them, or open again. None in a narrow header: Edit and × stay in.
        let diff = self.model.viewer(id).filter(|view| !view.stretches().is_empty() && !self.header_narrow(id));
        let folds = diff.map(|view| if view.only_changes() { "Whole file" } else { "Only changes" }).map(|word| {
            word_for("folds", word, false, format!("diff-folds:{id}"), Action::DiffFold { pane: id, at: None })
        });
        // After a copy from it or a paste into it: "Copied 3 lines" in the header, and one pulse.
        let now = now_ms();
        let clip = self.model.clip.as_ref().filter(|clip| clip.pane == Some(id) && clip.shows(now));
        // The border: a paste's, or a copy's with no cells on screen; a paste's tints the pane too.
        let ring = self.clip_lights(id).filter(|(lit, _)| lit.ring).map_or(0., |(_, glow)| glow);
        let tint = clip.is_some_and(|clip| clip.verb == Verb::Pasted);
        let clip = clip.map(|clip| div().flex_none().text_color(rgb(theme::PRIMARY)).child(clip.text.clone()));
        // The pane being annotated has its tools in its header.
        let drawn_on = self.model.annotated().filter(|m| m.pane == Some(id) && self.shots.contains_key(&m.n));
        let strip = drawn_on.map(|material| self.annotate_strip(material, cx));
        // flex_none: a short pane must not squeeze the header, or a raised bar would overlap the pane above.
        let label = label_of(&pane.kind, title.clone());
        // Focus: a line in the mode's accent over the header's foot and its 1pt border, taking no room.
        // A raised window with a title bar covers the header: the line goes in the 2pt gap above it.
        // Agent mode's level, where a task may use the pane, takes the line's place on any pane.
        let focus = theme::focus_line(self.model.focused == Some(id), self.model.mode());
        let accent = self.agent_header_line(id).or(focus);
        let covered = bar > 0.0 && self.model.live == Some(id);
        let line = |d: Div| d.absolute().left_0().right_0().h(px(theme::FOCUS_LINE));
        let (line, top_line) = match accent {
            Some(colour) if covered => (None, Some(line(div()).top_0().bg(rgb(colour)))),
            Some(colour) => (Some(line(div()).bottom(px(-1.)).bg(rgb(colour))), None),
            None => (None, None),
        };
        let tabs = self.pane_tab_strip(id, cx);
        // A web page in tabs: its address row under the strip, as a browser's.
        let address_row = match (&tabs, &pane.kind) {
            (Some(_), Kind::Web { url, profile }) => Some(
                div()
                    .flex_none()
                    .h(px(PANE_HEADER))
                    .px_2()
                    .flex()
                    .items_center()
                    .bg(rgb(theme::RAISED))
                    .border_b_1()
                    .border_color(rgb(theme::BORDER))
                    .text_xs()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.dispatch(Action::Focus { pane: id }, this.input, window, cx);
                        }),
                    )
                    .child(self.web_header(id, url, profile.as_deref(), cx)),
            ),
            _ => None,
        };
        // Zen's one row: its way out, and room for the window's lights.
        let zen = self.zen_header(id);
        let leave = zen.then(|| self.zen_button(cx));
        // The header is the pane's handle: a drag of it carries the pane to a drop zone or a tab.
        let header = div()
            .id(("header", id))
            .on_drag(DraggedPane(id), pane_drag(cx.weak_entity(), id, label))
            .flex_none()
            .h(px(if zen { TOP_BAR } else { titlebar::header(bar, PANE_HEADER) }))
            .px_2()
            .when(zen, |d| d.pl(px(TRAFFIC_LIGHTS)))
            .flex()
            .items_center()
            .justify_between()
            .relative()
            .bg(rgb(theme::RAISED))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_xs()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    // Its title's menu open: the pane is focused already, and a Focus would close the
                    // menu the title's click then opens again, not toggles shut.
                    let of = this.model.row_menu_of();
                    if of.is_some_and(|of| matches!(of, MenuOf::Title(at) | MenuOf::Crumb(at, _) if *at == id)) {
                        return;
                    }
                    this.dispatch(Action::Focus { pane: id }, this.input, window, cx);
                }),
            )
            .child(mark(&self.marks, Mark::Header(id)))
            .gap_2()
            // A task's agent records this terminal: the dot, the time and ■, first, so no title hides it.
            .children(self.record_header(id, cx))
            // The title keeps a minimum; past it the title is cut, then the hint.
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(if self.header_narrow(id) { HEADER_NARROW_TITLE_MIN } else { HEADER_TITLE_MIN }))
                    .gap_2()
                    .overflow_hidden()
                    .items_center()
                    .children(icon.map(|icon| img(icon).size(px(14.)).flex_none()))
                    // A pane of several tabs: their strip in the title's place.
                    .child(match (tabs, &pane.kind) {
                        (Some(strip), _) => strip,
                        (None, Kind::Web { url, profile }) => self.web_header(id, url, profile.as_deref(), cx),
                        (None, Kind::File { .. }) => self.header_crumbs(id, title, cx),
                        (None, _) => self.header_title(id, title, cx),
                    })
                    // A filled slot says so.
                    .children(self.slot_mark(id)),
            )
            .child(self.controls.mark(format!("header:{id}")))
            // A transcript's indicator never shrinks: it shows while one is on.
            .children(self.listen_header(id, cx))
            // Agent mode's robot: what the workspace's task may do here. Shrinks to its glyph.
            .children(self.agent_header(id, cx))
            // The app's fuller accessibility tree, while ottospace (or someone) has it on.
            .children(self.ax_header(id, cx))
            // A window its app opened by itself, floating: offered here, with why it is in no pane.
            .children(self.offer_header(id, cx))
            // A program's ask to copy: it waits here for the user's Copy, Always or ×.
            .children(self.copy_header(id, cx))
            // `fit` and × never shrink, so they stay in the header however narrow the pane.
            .child(
                // The task of its tab: the same badge as on the bar.
                div()
                    .flex()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .children(clip)
                    .children(flag)
                    .children(hint)
                    .children(word)
                    .children(meter)
                    .children(sides)
                    .children(folds)
                    .children(edit)
                    .children(strip)
                    // ⋯: keep this pane as a slot, or edit the slot it is.
                    .children(self.stage_back(id, cx))
                    .children(self.slot_dots(id, cx))
                    .children(leave)
                    .child(
                        div()
                            .id(("close", id))
                            .child(mark(&self.marks, Mark::Close(id)))
                            .flex_none()
                            .px_1()
                            .cursor_pointer()
                            .hover(|s| s.text_color(rgb(theme::ERROR)))
                            .child("×")
                            .child(self.controls.mark(format!("close:{id}")))
                            // The press must not reach the header: an unsteady click would start a drag.
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| this.close_pane(id, window, cx))),
                    ),
            )
            .children(line);
        // Once its picture is taken. Until then the pane draws as ever.
        let taken = |material: &&ottospace_core::capture::Material| self.shots.contains_key(&material.n);
        let annotated = self.model.annotated().filter(|material| material.pane == Some(id)).filter(taken);
        let content = if let Some(material) = annotated {
            self.render_annotate(material, cx)
        } else if let Some(hosted) = self.hosted.get(&id) {
            // While live, keep showing the last frame under the real window, so any gap during a swap is invisible.
            match hosted.held() {
                Some((buffer, stale)) => {
                    // At its own size at the top left, where the live window sits: a window smaller
                    // than the pane is neither stretched nor centred.
                    let preview = hosted.preview.clone();
                    let (radius, cropped) = (hosted.radius, hosted.shown_crop > 0.0);
                    let content = size(px(hosted.content.width as f32), px(hosted.content.height as f32));
                    // Until a frame of the new size comes, the old one as the window was, and its corners.
                    let stale = stale.map(|([x, y, w, h], cut)| {
                        (point(px(x as f32), px(y as f32)), size(px(w as f32), px(h as f32)), cut)
                    });
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(px(hosted.shown.width as f32))
                        .h(px(hosted.shown.height as f32))
                        // The wheel enters the app, and the scroll is passed on to its window.
                        .on_scroll_wheel(
                            cx.listener(move |this, e: &ScrollWheelEvent, window, cx| {
                                this.app_wheel(id, e, window, cx)
                            }),
                        )
                        .overflow_hidden()
                        .child(match stale {
                            Some((at, held, _)) => {
                                surface(buffer).absolute().left(at.x).top(at.y).w(held.width).h(held.height)
                            }
                            None => surface(buffer).size_full(),
                        })
                        // Record where the preview is drawn (e2e reads it), and mask the window's
                        // corners there: the ring is the whole window's, clipped to the preview,
                        // so a window cut off by the pane gets no corners at the cut.
                        .child(
                            canvas(
                                move |bounds, _, _| preview.set(bounds),
                                move |bounds, _, window, _| {
                                    let (whole, cropped) = match stale {
                                        Some((at, held, cut)) => {
                                            (Bounds { origin: bounds.origin + at, size: held }, cut)
                                        }
                                        None => (Bounds { origin: bounds.origin, size: content }, cropped),
                                    };
                                    paint_corner_mask(whole, bounds, radius, cropped, window)
                                },
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                        .into_any_element()
                }
                None => div().child("waiting for frames…").into_any_element(),
            }
        } else if let Some(tabs) = self.model.viewer(id).and_then(|view| view.routine.clone()) {
            self.routine_viewer(id, &tabs, cx)
        } else if let Kind::File { path } = &pane.kind {
            self.viewer_body(id, path, cx)
        } else if let Kind::Explorer { root } = &pane.kind {
            self.explorer_body(id, root, cx)
        } else if let Kind::Review { root } = &pane.kind {
            self.review_body(id, root, cx)
        } else if let (Kind::Web { .. }, Some(stop)) = (&pane.kind, self.web.stopped(id)) {
            self.page_stop_body(Some(id), None, stop, cx)
        } else if let Kind::Web { url, .. } = &pane.kind {
            let body = self.web_body(id, url, cx);
            match self.render_local_ask(id, cx) {
                Some(card) => div().relative().size_full().child(body).child(card).into_any_element(),
                None => body,
            }
        } else if let Kind::Page { page: ottospace_core::model::web::Page::Desktop { host } } = &pane.kind {
            self.desktop_body(id, host, cx)
        } else if let Kind::Page { page } = &pane.kind {
            match self.page_path(page).map(|path| web::local_url(&path)) {
                // Its renderer ended: why, and Reload after a crash.
                Some(url) => match self.web.stopped(id) {
                    Some(stop) => self.page_stop_body(Some(id), None, stop, cx),
                    None => {
                        let body = self.web_body(id, &url, cx);
                        let body = match self.steps.rects.get(&id) {
                            Some(rects) => {
                                let marks = self.controls.marks(rects.clone());
                                div().relative().size_full().child(body).child(marks).into_any_element()
                            }
                            None => body,
                        };
                        let body = match self.render_applet_card(id, cx) {
                            Some(card) => div().relative().size_full().child(body).child(card).into_any_element(),
                            None => body,
                        };
                        match self.design_bar(id, cx) {
                            Some(bar) => {
                                let page = div().flex_1().min_h_0().child(body);
                                div().size_full().flex().flex_col().child(page).child(bar).into_any_element()
                            }
                            None => body,
                        }
                    }
                },
                None => {
                    let gone = match page {
                        ottospace_core::model::web::Page::Steps { .. } => "Its steps are no longer kept",
                        _ => "Its file is gone",
                    };
                    div().p_3().text_sm().text_color(rgb(theme::MUTED)).child(gone).into_any_element()
                }
            }
        } else if let Kind::Conversation { subject } = &pane.kind {
            // The one shown is drawn here; another on show, by a page of its own (`chat_kept_sync`);
            // one kept behind waits to be shown.
            let shown = self.model.talk.as_ref().is_some_and(|talk| talk.open && talk.task == *subject);
            let drawn = match shown {
                true => self.render_talk(None, cx),
                false => self.chat_page_kept_body(id, subject, cx),
            };
            drawn.or_else(|| self.done_body(id, cx)).unwrap_or_else(|| {
                div().p_3().text_sm().text_color(rgb(theme::MUTED)).child("Not shown").into_any_element()
            })
        } else if let Kind::Inspector { .. } = &pane.kind {
            // The inspector in its pane, as wide as the pane was last drawn.
            // Its first frame has no bounds yet (zero): the drawer's width until it has.
            let width = self.cells.get(&id).map(|c| f32::from(c.get().size.width)).filter(|w| *w > 1.).unwrap_or(360.);
            self.render_inspector(width, cx).unwrap_or_else(|| div().into_any_element())
        } else if let Kind::WebTools { of } = &pane.kind {
            match self.model.pane(*of) {
                Some(_) => self.web_body(id, "", cx),
                None => div().p_3().text_sm().text_color(rgb(theme::MUTED)).child("Its page closed").into_any_element(),
            }
        } else if let Some(terminal) = self.terminals.get(&id) {
            let screen = terminal.screen();
            let cell = self.cell;
            let mode = self.model.mode();
            let has_keys =
                self.model.focused == Some(id) && matches!(mode, Mode::Normal | Mode::Visual) && !self.model.keys;
            // ⌘ held over a link: underlined, the pointing hand, and an OSC 8 link's real target
            // under it when its text says something else.
            let link = self.link_hover.filter(|(pane, _)| *pane == id).and_then(|(_, at)| terminal.link_at(at));
            let underline = link.as_ref().map(|link| link.cells.clone()).unwrap_or_default();
            let area = self.cells.get(&id).map(|c| c.get().size).unwrap_or_default();
            let target = link.as_ref().filter(|link| link.differs).and_then(|link| {
                let (row, col, _) = *link.cells.first()?;
                let below = link.cells.last().map_or(row, |cells| cells.0) + 1;
                const WIDE: f32 = 420.;
                let tip = ui::tooltip(link.url.clone().into(), ui::Tip::Hint).max_w(px(WIDE)).absolute();
                // Under the link, or over it near the pane's bottom; kept inside its right edge.
                let tip = match cell.height * (below + 3) as f32 <= area.height {
                    true => tip.top(cell.height * below as f32 + px(2.)),
                    false => tip.bottom(area.height - cell.height * row as f32 + px(2.)),
                };
                Some(match cell.width * col as f32 + px(WIDE) <= area.width {
                    true => tip.left(cell.width * col as f32),
                    false => tip.right(px(0.)),
                })
            });
            let grid = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| terminal::paint(&screen, bounds, cell, has_keys, &underline, window),
            )
            .size_full();
            // A test run's city under this terminal (`city_under`): its folder's city, then the
            // pane's background at the opacity asked, then the text.
            let under = self.city_under.filter(|(pane, _)| *pane == id).map(|(_, opacity)| {
                let at = ottospace_core::model::city::At::Pane(id);
                let city = self.render_city(home::Floor::Pane(id), at, div().into_any_element(), cx);
                let scrim = div().absolute().size_full().bg(gpui::Hsla::from(rgb(theme::BACKGROUND)).opacity(opacity));
                div().absolute().size_full().child(city).child(scrim)
            });
            let grid = match under {
                Some(under) => div().relative().size_full().child(under).child(grid).into_any_element(),
                None => grid.into_any_element(),
            };
            // A copy's cells pulse in the focus colour, over the text.
            let flash =
                self.clip_lights(id).filter(|(lit, glow)| !lit.cells.is_empty() && *glow > 0.).map(|(lit, glow)| {
                    let color = gpui::Hsla::from(rgb(theme::PRIMARY)).opacity(glow * 0.35);
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            for (row, from, to) in &lit.cells {
                                let origin =
                                    bounds.origin + point(cell.width * *from as f32, cell.height * *row as f32);
                                let size = size(cell.width * (to + 1 - from) as f32, cell.height);
                                window.paint_quad(fill(Bounds { origin, size }, color));
                            }
                        },
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                });
            // The scrollback as a scroll area: the screen is its last page.
            let ((_, rows), (back, history), line) =
                (terminal.grid_size(), terminal.scrollback(), f32::from(cell.height));
            let extent = Extent {
                viewport: rows as f32 * line,
                content: (history + rows) as f32 * line,
                offset: history.saturating_sub(back) as f32 * line,
            };
            // Shown by the user's own scrolls, not by output arriving. A press beside the thumb
            // is the terminal's: a selection, or the program's own mouse.
            let (scroll_to, scrolls) = (terminal.scroller(), terminal.scrolls() as f32);
            // No edge fade: a terminal's lines run to its edges.
            let scrollbar = self.bars.overlay(
                &format!("terminal:{id}"),
                scrollbar::Axis::Down,
                false,
                None,
                move || (extent, scrolls),
                move |offset, _| scroll_to(history.saturating_sub((offset / line).round() as usize)),
            );
            div()
                .absolute()
                .size_full()
                .on_scroll_wheel(cx.listener(move |this, e: &ScrollWheelEvent, _, cx| {
                    this.wheel(id, e.delta, Some((e.position, e.modifiers)), cx)
                }))
                // Files from Finder: their paths are typed in, quoted (`Action::PaneDrop`).
                .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(rgb(theme::SELECTED)))
                .on_drop(cx.listener(move |this, dropped: &gpui::ExternalPaths, window, cx| {
                    let (paths, unreadable) = dropped_names(dropped.paths());
                    drop(this.dispatch(Action::PaneDrop { pane: id, paths, unreadable }, this.input, window, cx));
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        this.terminal_mouse_down(id, e, window, cx)
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| this.terminal_button(id, e, Button::Right, cx)),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| this.terminal_button(id, e, Button::Middle, cx)),
                )
                .when(link.is_some(), |d| d.cursor(CursorStyle::PointingHand))
                .child(grid)
                .children(flash)
                .children(target)
                .child(scrollbar)
                .children(self.dictate_ring(dictate::Spot::Pane(id)))
                .children(self.dictate_chip(id, cx))
                .children(self.dictate_card_view(id))
                .into_any_element()
        } else {
            match pane.kind {
                Kind::Terminal => {
                    div().text_sm().text_color(rgb(theme::ERROR)).child("the shell did not start").into_any_element()
                }
                // An app that remade its window: the pane waits, offering the new one.
                Kind::Empty if let Some(body) = self.offer_body(id, cx) => body,
                // A slot that waits says what for, and what it offers.
                Kind::Slot { .. } if let Some(body) = self.slot_body(id, cx) => body,
                // Its tab's city, as an empty place's, without the hints over it.
                Kind::City => {
                    let floor = home::Floor::Pane(id);
                    let at = ottospace_core::model::city::At::Pane(id);
                    let city = self.render_city(floor, at, self.lattice(floor), cx);
                    div().relative().size_full().overflow_hidden().child(city).into_any_element()
                }
                _ => {
                    // A rebuilt tab's pane that could not be filled says why.
                    let why = self.unfilled_why(id).map(|why| div().text_sm().text_color(rgb(theme::MUTED)).child(why));
                    // A restored app pane that waits: the user's click hosts its app's window, started if need be.
                    let open = self.unfilled_app(id).map(|name| {
                        list_button(("unfilled-open", id as usize), false)
                            .child(self.controls.mark(format!("unfilled-open:{id}")))
                            .child(format!("Open {name}"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                drop(this.dispatch(Action::UnfilledOpen { pane: id }, this.input, window, cx))
                            }))
                    });
                    let above = (why.is_some() || open.is_some()).then(|| {
                        div().flex().flex_col().items_center().gap_2().children(why).children(open).into_any_element()
                    });
                    self.render_empty(home::Floor::Pane(id), above, self.caps_drawn.get(), cx)
                }
            }
        };
        // The content sits 2pt inside the pane. A live app window is placed over it, and without
        // the gap that window's own edge covers the pane's border.
        let inner = div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            // Record the content's layout bounds: AX matches the real window to it; e2e reads it.
            .child(canvas(move |bounds, _, _| cell.set(bounds), |_, _, _, _| {}).absolute().size_full())
            .child(self.controls.mark(format!("pane:{id}")))
            .child(content)
            // Grouped offers' open list, over the body's top right, under the chip.
            .children(self.offer_list(id, cx));
        // The click handler is on the content, not the padded body: a click in the 2pt gap would be
        // replayed at a point the app window does not cover, land on ottospace again, and loop.
        let inner = inner.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, window, cx| this.click_pane(id, e, window, cx)),
        );
        // With a title bar, the header sits inside the 2pt gap too, so the raised live window's bar
        // covers it exactly and the gap stays on all four sides.
        let body = div().id(("pane", id)).flex_1().min_h_0().when(bar == 0.0, |d| d.p(px(2.))).child(inner);

        // While another pane is live, fade this one: input goes to the live app, not here.
        let faded = self.model.live.is_some_and(|live| live != id);
        div()
            .flex_1()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .border_1()
            // Neutral on every pane: the header's line marks focus (`theme::focus_line`).
            .border_color(rgb(theme::BORDER))
            .when(faded, |d| d.opacity(0.5))
            .relative()
            .when(bar > 0.0, |d| d.p(px(2.)))
            .child(
                canvas(move |bounds, _, _| frame.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full(),
            )
            .child(header)
            .children(address_row)
            .child(body)
            .children(top_line)
            // The pulse: the border and a tint in the focus colour, over the pane, taking no clicks.
            .when(ring > 0., |d| {
                let color = gpui::Hsla::from(rgb(theme::PRIMARY));
                let border = div().absolute().inset_0().border_2().border_color(color.opacity(ring));
                d.child(border.when(tint, |b| b.bg(color.opacity(ring * 0.1))))
            })
            // An agent's act replayed over the pane: under the overlays, taking no click.
            .children(self.ghosts.layers.borrow_mut().remove(&id))
            .on_drop(cx.listener(move |this, dragged: &DraggedPane, window, cx| {
                let zone = this.drop_zone(dragged.0, window.mouse_position()).filter(|(target, _)| *target == id);
                if let Some((target, zone)) = zone {
                    this.dispatch(Action::DropPane { source: dragged.0, target, zone }, this.input, window, cx);
                }
            }))
            // The drop indicator: the half an edge drop would take, or the whole pane for a swap.
            .children(self.drop_at.filter(|(target, _)| *target == id && cx.has_active_drag()).map(|(_, zone)| {
                let mark = div().absolute().bg(rgb(theme::PRIMARY)).opacity(0.25);
                match zone {
                    Zone::Left => mark.top_0().left_0().h_full().w(relative(0.5)),
                    Zone::Right => mark.top_0().right_0().h_full().w(relative(0.5)),
                    Zone::Top => mark.top_0().left_0().w_full().h(relative(0.5)),
                    Zone::Bottom => mark.bottom_0().left_0().w_full().h(relative(0.5)),
                    Zone::Center => mark.top_0().left_0().size_full(),
                }
            }))
    }

    /// Leaves render as panes; splits as a row (`Right`) or column (`Down`), `a` taking `ratio` of it.
    fn render_node(&self, node: &Node, cx: &mut Context<Self>) -> AnyElement {
        match node {
            Node::Leaf(_) if self.stage_leaf(node) => div().flex_1().into_any_element(),
            Node::Leaf(id) => match self.model.pane(*id) {
                Some(pane) => self.pane_revealed(*id, self.render_pane(pane, cx).into_any_element()),
                None => div().into_any_element(),
            },
            // Its place is the other side's while it is on the rail's display (`stage`).
            Node::Split { a, b, .. } if self.stage_leaf(a) => self.render_node(b, cx),
            Node::Split { a, b, .. } if self.stage_leaf(b) => self.render_node(a, cx),
            Node::Split { axis, ratio, a, b } => {
                let down = *axis == Axis::Down;
                // `a` gets its share of the split; `b` takes what is left.
                let first = div().flex_none().flex().overflow_hidden();
                let first = if down { first.w_full().h(relative(*ratio)) } else { first.h_full().w(relative(*ratio)) };
                let second = div().flex_1().min_w_0().min_h_0().flex().overflow_hidden();
                let split = div()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .flex()
                    .when(down, |d| d.flex_col())
                    .child(first.child(self.render_node(a, cx)))
                    .child(second.child(self.render_node(b, cx)));
                // Its divider's grab, drawn last: over both sides.
                self.divider_grab(split, node, cx).into_any_element()
            }
        }
    }

    /// Top bar, drawn where the system title bar was: tabs on the left, new-tab and split
    /// buttons on the right.
    /// `room`: the points the top row has for its spaces.
    /// The colour a space is drawn in: its task's (`Model::space_task`), else the accent.
    fn space_colour(&self, of: &Owner) -> theme::Token {
        let task = self.model.space_task(of).and_then(|id| self.model.tasks.get(id));
        task.map_or(theme::PRIMARY, |task| theme::identity(task.colour))
    }

    /// The space carried along the top row, while the drag lasts: its place, and the one it would take.
    fn space_carried(&self, cx: &App) -> Option<(usize, usize)> {
        let reorder = self.model.reorder().filter(|_| cx.has_active_drag())?;
        let ReorderItem::Space { of } = &reorder.item else { return None };
        let from = self.model.shown_spaces().iter().position(|space| space.of == *of)?;
        Some((from, reorder.to))
    }

    /// What a space is called on the top row.
    /// The top row, in the window bar beside the traffic lights: a tab a space, the selected one
    /// raised with a line in its colour along its top; a quiet × hides one. They shrink, then
    /// clip: the + and the buttons on the right always show.
    fn render_spaces(
        &self,
        left: f32,
        room: f32,
        (reserve, whole): (f32, f32),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = self.model.space().clone();
        let shown = self.model.shown_spaces();
        // As Chrome's tabs: they share the row evenly (`share`, up to `MAX_SPACE`), the selected at
        // least `TITLED_SPACE` (none on Home, which is off the row). Under `MIN_SPACE` a space not selected
        // is its icon alone, its title on hover; under `BADGE_SPACE` those that do not fit give way
        // to a count: the selected space always shows.
        // The row is the selected workspace's header (⌘P switches).
        let header = true;
        let others = shown.iter().filter(|space| !header && space.of != selected).count();
        let titled = usize::from(selected != Owner::Home);
        let selected_width = if room < BADGE_SPACE + TITLED_SPACE { MIN_SPACE } else { TITLED_SPACE };
        // Several tasks: room for `N tasks ▾` and the badges past the first (11 points each), or
        // a long title would clip them.
        let picks = self.model.space_picks(&selected).len();
        let stack = (picks.min(5).saturating_sub(1) * 11) as f32;
        let selected_width = selected_width + if picks > 1 { TASKS_PILL + stack } else { 0. };
        let even = room / (others + titled).max(1) as f32;
        let share =
            if titled == 0 || even >= selected_width { even } else { (room - selected_width) / others.max(1) as f32 };
        let share = share.clamp(BADGE_SPACE, MAX_SPACE).floor();
        let selected_width = selected_width.max(share);
        let compact = share < MIN_SPACE;
        let fits = |n: usize| titled as f32 * selected_width + n as f32 * BADGE_SPACE <= room;
        let badges = if fits(others) { others } else { (0..others).rev().find(|n| fits(n + 1)).unwrap_or(0) };
        // An icon alone of a workspace says which: two letters, told apart (`talk::monograms`).
        let titles: Vec<String> =
            shown.iter().filter(|_| compact).map(|space| self.model.space_title(&space.of)).collect();
        let letters = ottospace_core::talk::monograms(&titles.iter().map(String::as_str).collect::<Vec<_>>());
        let mut room_for = badges;
        let mut shown: Vec<(usize, &Space)> = shown
            .into_iter()
            .enumerate()
            .filter(|(_, space)| {
                let keep = space.of == selected || room_for > 0;
                if keep && space.of != selected {
                    room_for -= 1;
                }
                keep
            })
            .collect();
        // The space carried is not drawn: the others close up, sized as with it, and a bar shows
        // where it lands: before the one at `to` among them, else after the last drawn before (true).
        let (mut bar, carried) = (None, self.space_carried(cx));
        if let Some((from, to)) = carried {
            shown.retain(|(place, _)| *place != from);
            let target = (0..self.model.shown_spaces().len()).filter(|place| *place != from).nth(to);
            let drawn = shown.iter().map(|(place, _)| *place);
            bar = match target {
                Some(at) if drawn.clone().any(|place| place == at) => Some((at, false)),
                _ => drawn.filter(|place| target.is_none_or(|at| *place < at)).last().map(|place| (place, true)),
            };
        }
        let more = others - badges;
        let dots = self.model.listen_dots();
        // A working space's mark breathes, slowly and faintly; under Reduce Motion it stays lit.
        let breath = space_breath(dial::calm());
        let breathing = Cell::new(false);
        // The heard pane's space left off for room: the count carries its dot.
        let dot_in_more = dots.iter().any(|dot| {
            matches!(dot, ottospace_core::listen::Dot::Space(of)
            if !shown.iter().any(|(_, space)| space.of == *of))
        });
        // The one name typed in an item on the top row, drawn once.
        let typed = matches!(&self.model.inline_input, Some(InlineInput::Workbook { .. }));
        let mut field = typed.then(|| self.render_field("name", cx));
        // The header's click opens its closed conversation (`space_click`): the chip is the selected space's.
        let header_reopens = header && self.model.agent_chip().is_some_and(|chip| chip.space.is_some());
        // The header's name typed: its field takes the press.
        let header_typed = header
            && matches!((&self.model.inline_input, &selected),
                (Some(InlineInput::Workbook { workbook, .. }), Owner::Workbook { id }) if workbook == id);
        // As the header: where its work is, repository › worktree, and that checkout's pull request.
        let tail = std::cell::RefCell::new(Vec::<AnyElement>::new());
        let (mut context, mut pr) = header.then(|| self.header_where(cx)).unwrap_or_default();
        let back = self.render_back(cx);
        let forward = self.render_forward(cx);
        let spaces = shown.into_iter().map(|(place, space)| {
            let of = space.of.clone();
            // The pane being heard is in this space, selected or not: a red dot at its corner.
            // As the header, it carries the dot of a space not drawn.
            let heard = (dots.contains(&ottospace_core::listen::Dot::Space(of.clone()))
                || (header && dot_in_more && of == selected))
                .then(|| self.off_show_dot(format!("listen-dot:space:{place}"), cx).top(px(5.)).left(px(3.)));
            let on = of == selected;
            let small = compact && !on;
            // A workspace's × closes it, Undo offered; another space's hides it.
            let closes = matches!(of, Owner::Workbook { .. });
            let title = self.model.space_title(&of);
            // The header of a workspace whose conversation is closed: its click opens it (`space_click`).
            let reopens = on && header_reopens;
            let tip: SharedString =
                if reopens { format!("{title}\nOpen the conversation · ⌘⇧R") } else { title.clone() }.into();
            let colour = self.space_colour(&of);
            let count = self.model.space_tabs(&of).len();
            // A task's badge, a lone app's icon, a workbook's glyph; a session's chat
            // none. Which one is the core's (`Model::glyph`).
            let glyph = self.model.glyph(&of);
            let lead = match (&glyph, &of) {
                // As its pane header's icon, at the house's size.
                (Glyph::App { name }, _) if self.icons.contains_key(name) => {
                    Some(img(self.icons[name].clone()).size(px(16.)).flex_none().into_any_element())
                }
                // Its tasks' badges, the one in front first and on top, the others dimmed behind it.
                (Glyph::Tasks, _) => {
                    let tasks = self.model.space_stack(&of);
                    // The most urgent carries the space's activity when no badge drawn says it.
                    let urgent = self.model.space_badges(&of).first().copied();
                    let space = self.model.space_activity(&of);
                    let badges: Vec<Div> = tasks
                        .iter()
                        // Small, as many as its share holds: each 11 points past the first's 18.
                        .take(if small { ((share - 18.) / 11.) as usize + 1 } else { 5 }.min(5))
                        .filter_map(|id| {
                            let least = if Some(*id) == urgent { space } else { repo_dots::Activity::Idle };
                            self.activity_badge(*id, 18., least, breath, &breathing)
                        })
                        .collect();
                    // Each 11 points right of the one before; drawn last to first, so the first is on top.
                    let width = 18. + 11. * badges.len().saturating_sub(1) as f32;
                    let placed = badges.into_iter().enumerate().rev();
                    let behind = |at: usize| if at > 0 { 0.5 } else { 1. };
                    let placed = placed.map(|(at, badge)| {
                        div().absolute().top_0().left(px(11. * at as f32)).opacity(behind(at)).child(badge)
                    });
                    Some(div().relative().flex_none().w(px(width)).h(px(18.)).children(placed).into_any_element())
                }
                // A workspace, or a task's whose tasks are all done: a quiet dot, lit as a checkout's
                // while work goes on there. Never blank when small.
                (_, Owner::Workbook { .. }) | (Glyph::Name, Owner::Task { .. }) => {
                    let activity = self.model.space_activity(&of);
                    let working = activity == repo_dots::Activity::Working;
                    breathing.set(breathing.get() || working && breath.is_some());
                    let dot = self.activity_dot(repo_dots::Dot { activity, task: None, pulse: None });
                    let opacity = breath.filter(|_| working).unwrap_or(1.);
                    let dot = div().flex_none().p(px(3.)).opacity(opacity).child(dot);
                    // Its icon alone: its letters, a lit dot at their corner (Chrome's favicon, not a blank).
                    let lead = match small {
                        false => dot,
                        true => div()
                            .relative()
                            .flex_none()
                            .w(px(22.))
                            .h(px(18.))
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(theme::BORDER_STRONG))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .child(letters[place].clone())
                            .when(activity != repo_dots::Activity::Idle, |d| {
                                d.child(dot.absolute().top(px(-6.)).right(px(-6.)))
                            }),
                    };
                    Some(lead.into_any_element())
                }
                (_, Owner::Session { .. }) if small => Some(div().child(letters[place].clone()).into_any_element()),
                _ => None,
            };
            let hide = (!header && !small && (on || share >= NARROW_SPACE)).then(|| {
                div()
                    .id(("space-hide", place))
                    .flex_none()
                    .px_1()
                    .rounded_sm()
                    .text_color(rgb(theme::MUTED))
                    .opacity(if on { 0.8 } else { 0.0 })
                    .group_hover("space", |s| s.opacity(0.8))
                    .hover(|s| s.bg(rgb(theme::SELECTED)).text_color(rgb(theme::TEXT)))
                    .child("×")
                    .child(self.controls.mark(format!("space-hide:{place}")))
                    .tooltip(move |_, cx| {
                        let tip = if closes {
                            "Close: Undo on the toast · ⌘⌃W"
                        } else {
                            "Hide: nothing in it stops · ⌘⌃W"
                        };
                        AnyView::from(cx.new(|_| Tooltip(tip.into())))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.hide_space(Some(place), window, cx);
                    }))
            });
            // A workspace's …: its menu, Rename (`MenuOf::Space`).
            let dots = match &of {
                Owner::Workbook { id } if !small && (on || share >= NARROW_SPACE) => {
                    let (id, control) = (*id, format!("space-menu:{id}"));
                    let open = self.model.row_menu().is_some_and(|(menu, _)| menu.row == MenuOf::Space(id));
                    Some(
                        div()
                            .id(ElementId::Name(control.clone().into()))
                            .flex_none()
                            .px_1()
                            .rounded_sm()
                            .text_color(rgb(theme::MUTED))
                            .opacity(if on || open { 0.8 } else { 0.0 })
                            .group_hover("space", |s| s.opacity(0.8))
                            .when(open, |d| d.bg(rgb(theme::SELECTED)))
                            .hover(|s| s.bg(rgb(theme::SELECTED)).text_color(rgb(theme::TEXT)))
                            .child("…")
                            .child(self.controls.mark(control))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation(); // not a click on the space
                                this.open_row_menu(MenuOf::Space(id), false, window, cx);
                            })),
                    )
                }
                _ => None,
            };
            // The selected space's tasks, two or more: `3 tasks ▾`, a menu to put one in front.
            let picks = self.model.space_picks(&of).len();
            let tasks = (on && picks > 1).then(|| {
                let row = MenuOf::SpaceTasks(of.clone());
                let open = self.model.row_menu().is_some_and(|(menu, _)| menu.row == row);
                div()
                    .id("space-tasks")
                    .flex_none()
                    .px_1p5()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(theme::BORDER_STRONG))
                    .text_xs()
                    .text_color(rgb(theme::MUTED))
                    .when(open, |d| d.bg(rgb(theme::SELECTED)))
                    .hover(|s| s.bg(rgb(theme::SELECTED)).text_color(rgb(theme::TEXT)))
                    .child(format!("{picks} tasks ▾"))
                    .child(self.controls.mark("space-tasks"))
                    .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("This workspace's tasks · ⌘⌥] / ⌘⌥[".into()))))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation(); // not a click on the space
                        this.open_row_menu(row.clone(), false, window, cx);
                    }))
            });
            // The header's … goes to the row's right (`tail`), by its + and split buttons.
            let dots = if on && header {
                tail.borrow_mut().extend(dots.map(IntoElement::into_any_element));
                None
            } else {
                dots
            };
            let to = of.clone();
            // A workspace's name typed in its item (its right click's Rename).
            let book = match of {
                Owner::Workbook { id } => Some(id),
                _ => None,
            };
            let renaming = book.is_some_and(|id| {
                matches!(&self.model.inline_input,
                    Some(InlineInput::Workbook { workbook, .. }) if *workbook == id)
            });
            let dragged = reorder::DraggedItem { item: ReorderItem::Space { of: of.clone() }, place };
            let bar = bar.filter(|(at, _)| *at == place).map(|(_, after)| reorder::bar(&self.controls, true, after));
            div()
                .id(("space", place))
                .group("space")
                // Not carried while its name is typed, nor the header.
                .when(!renaming && !header, |d| {
                    d.on_drag(dragged, |_, _, _, cx| cx.new(|_| gpui::EmptyView)).on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &MouseDownEvent, _, _| this.reorder_from = Some(e.position)),
                    )
                })
                .relative()
                .h_full()
                // Each its share of the row; the selected keeps its name (`selected_width`).
                // Its name typed: room for it, as the selected's.
                .when(!(on && header), |d| d.w(px(if on || renaming { selected_width } else { share })))
                // Its title may be cut: whole on hover.
                .tooltip({
                    let tip = tip.clone();
                    move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.clone())))
                })
                .flex_none()
                // Short of the room counted (`room` guesses the buttons'), the others give way, not the row's end.
                .when(!on && !renaming, |d| d.flex_shrink().min_w(px(BADGE_SPACE)))
                // The header's title gives way first.
                .when(on && header, |d| d.flex_shrink().min_w_0())
                .overflow_hidden()
                .pl_3()
                .pr_1()
                // An icon alone, in the middle. After `pr_1`, which would win.
                .when(small, |d| d.px_0().justify_center())
                .flex()
                .items_center()
                .gap_2()
                // As the header: a title, not a tab (no divider, no raised fill, no line).
                .when(!header, |d| d.border_r_1().border_color(rgb(theme::BORDER)))
                .cursor_pointer()
                .text_sm()
                .when(on && header, |d| d.text_color(rgb(theme::TEXT)))
                .when(on && !header, |d| {
                    let line = div().absolute().top_0().left_0().right_0().h(px(2.)).bg(rgb(colour));
                    d.bg(rgb(theme::RAISED)).text_color(rgb(theme::TEXT)).child(line)
                })
                .hover(|s| s.text_color(rgb(theme::TEXT)))
                .child(mark(&self.marks, Mark::Space(place)))
                .children(heard)
                // As the header, where its work is comes first: a long title gives way, not the repository.
                .children(if on { std::mem::take(&mut context) } else { Vec::new() })
                .children(lead)
                .children((!small || renaming).then(|| match if renaming { field.take() } else { None } {
                    Some(field) => div().flex().flex_1().min_w_0().text_color(rgb(theme::MARK)).child(field),
                    None => {
                        let name = cut_text(title);
                        if header { name.flex_initial().min_w_0() } else { name.flex_1() }
                    }
                }))
                .children(
                    (count > 1 && !small)
                        .then(|| div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(count.to_string())),
                )
                .children(tasks)
                .children(dots)
                // Narrow, only the selected keeps its ×, as Chrome's tabs.
                .children(hide)
                .child(self.controls.mark_key(format!("space:{place}"), None))
                .children(bar)
                // A workspace's right click: its menu at the pointer (Rename).
                .when_some(book, |d, id| {
                    d.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_row_menu_at(MenuOf::Space(id), e.position, window, cx);
                        }),
                    )
                })
                // A tab dropped on a space moves there.
                .drag_over::<DraggedTab>(|style, _, _, _| style.bg(rgb(theme::SELECTED)))
                .on_drop(cx.listener(move |this, dragged: &DraggedTab, window, cx| {
                    let at = TabAt::End(to.clone());
                    this.dispatch(Action::TabPlace { tab: Some(dragged.0), at }, this.input, window, cx);
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !renaming {
                        this.dispatch(Action::SpaceClick { index: place }, this.input, window, cx);
                    }
                }))
        });
        // The spaces left off for room: their count; a click goes on to the next space.
        let more = (more > 0).then(|| {
            div()
                .id("more-spaces")
                .relative()
                .when(dot_in_more, |d| {
                    d.child(self.off_show_dot("listen-dot:more".into(), cx).top(px(5.)).left(px(2.)))
                })
                .flex_none()
                .px_2()
                .h_full()
                .flex()
                .items_center()
                .text_xs()
                .cursor_pointer()
                .hover(|s| s.text_color(rgb(theme::TEXT)))
                .child(format!("+{more}"))
                .tooltip(move |_, cx| {
                    AnyView::from(cx.new(|_| Tooltip(format!("{more} more: ⌘⌃] and ⌘⌃[ go along the row").into())))
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.dispatch(Action::SpaceCycle { delta: 1 }, this.input, window, cx);
                }))
        });
        // As the header on Welcome nothing is drawn: the heard pane's dot stands alone.
        let lone_dot = (header && dot_in_more && selected == Owner::Home).then(|| {
            div()
                .relative()
                .flex_none()
                .w(px(12.))
                .h_full()
                .child(self.off_show_dot("listen-dot:more".into(), cx).top(px(5.)).left(px(2.)))
        });
        // With one tab there is no second row: the agent chip is here, in room kept for it (`chip_reserve`).
        let chip = self.agent_chip(TOP_BAR, Some(whole), cx).filter(|_| reserve > 0.).map(|(badge, whole)| {
            div().relative().flex_1().min_w(px(reserve)).h_full().flex().child(badge).child(whole)
        });
        // With tabs in panes the row shows the selected workspace alone: a new one would be out of sight.
        let new_space = (!header).then(|| {
            div()
                .id("new-workspace")
                .flex_none()
                .w(px(28.))
                .h(px(24.))
                .mx_1()
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_color(rgb(theme::MUTED))
                .hover(|s| s.bg(rgb(theme::SELECTED)).text_color(rgb(theme::TEXT)))
                .child("+")
                .child(self.controls.mark("top:new_workspace"))
                .tooltip(|_, cx| AnyView::from(cx.new(|_| Tooltip("New workspace".into()))))
                .on_click(cx.listener(|this, _, window, cx| this.new_workspace(window, cx)))
        });
        // The traffic lights sit over the left column: room for them only where it is narrower.
        let lights = (TRAFFIC_LIGHTS - left).max(0.);
        // The row sits below the selected space: a shadow at its foot, which only that space covers.
        let below = inner_shade(false, 7.).left(px(lights));
        // The header's title moves the window, unless its click reopens the conversation or a name is typed.
        self.title_held.set(!header || header_typed || header_reopens);
        let row = div()
            .h(px(TOP_BAR))
            .flex_none()
            .relative()
            .child(below)
            .pl(px(lights))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_color(rgb(theme::MUTED))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.dispatch(Action::Leave, this.input, window, cx);
                    this.bar_press(e, window);
                }),
            )
            .child(
                div()
                    .relative()
                    .flex_shrink()
                    .min_w_0()
                    .h_full()
                    .flex()
                    // Centred: stretched, the 24-point ‹ sat at the row's top.
                    .items_center()
                    .overflow_hidden()
                    .child(back)
                    .child(forward)
                    .children(spaces)
                    // The carried space's room, at the end: a release where the row was still drops.
                    .when(carried.is_some(), |d| d.child(div().flex_none().w(px(self.reorder_room))))
                    .on_drop(cx.listener(|this, dragged: &reorder::DraggedItem, window, cx| match dragged.item {
                        ReorderItem::Space { .. } => this.reorder_released(dragged, window, cx),
                        ReorderItem::Repo { .. } | ReorderItem::Project { .. } => this.reorder_cancel(window, cx),
                    })),
            )
            // Blank title bar the window is moved by, then the header's pull request and menu.
            .when(header, |d| d.child(div().flex_1().h_full()))
            .children(pr.take())
            .children(tail.take())
            .children(more)
            .children(lone_dot)
            // The header's own controls, then the row's: a rule between.
            .when(header, |d| d.child(div().flex_none().w(px(1.)).h(px(16.)).ml_1().bg(rgb(theme::BORDER))))
            .children(new_space)
            .children(chip)
            .child(self.render_top_buttons(cx));
        // A mark breathes: a redraw in 66 ms (15 a second is smooth for a 2.4 s breath, and not a
        // frame of the whole window at the display's rate), none once none does.
        if breathing.get() && !self.breath_due.replace(true) {
            self.space_pulse_frames.set(self.space_pulse_frames.get() + 1);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(66)).await;
                let _ = this.update(cx, |this, cx| {
                    this.breath_due.set(false);
                    cx.notify();
                });
            })
            .detach();
        }
        row
    }

    /// The task whose checkout the header shows: the selected space's front one (a joined task's
    /// own worktree), else a task's space's own.
    fn header_task(&self) -> Option<TaskId> {
        let space = self.model.space();
        self.model.tab_task().or(space.task())
    }

    /// The checkout the header shows: `header_task`'s conversation's (`chat_checkout`); else the
    /// workspace's worktree. None outside a listed checkout.
    fn header_checkout(&self) -> Option<String> {
        match self.header_task() {
            Some(id) => self.chat_checkout(&ottospace_core::talk::Subject::Task(id)),
            None => self.model.space_worktree(self.model.space()).map(String::from),
        }
    }

    /// The header's context: its checkout, repository › worktree, whole on hover;
    /// and, for the right, its pull request.
    fn header_where(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Option<AnyElement>) {
        let Some(checkout) = self.header_checkout() else { return (Vec::new(), None) };
        let checkout = checkout.as_str();
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        let place = self.model.where_at(checkout, home.as_deref());
        let tip: SharedString = place.full.clone().into();
        let tooltip = move |_: &mut Window, cx: &mut App| AnyView::from(cx.new(|_| Tooltip(tip.clone())));
        let Some(name) = place.repo else { return (Vec::new(), None) };
        // The repository stands out (a raised chip) and is never cut: the worktree and the title give way.
        let repo = div().id("top-where").flex_none().px_1p5().rounded_sm().bg(rgb(theme::RAISED)).text_sm();
        let repo = repo.font_weight(FontWeight::SEMIBOLD).text_color(rgb(theme::TEXT)).child(name);
        let mut parts = vec![repo.tooltip(tooltip.clone()).into_any_element()];
        // The worktree, quiet; its › goes with it.
        parts.extend(place.worktree.map(|name| {
            let sep = div().flex_none().text_color(rgb(theme::BORDER_STRONG)).child("›");
            let worktree = div().id("top-where-worktree").flex_shrink().min_w_0().overflow_hidden().flex();
            let worktree = worktree.items_center().gap_1().pr_1().text_xs().text_color(rgb(theme::MUTED));
            worktree.child(sep).child(cut_text(name)).tooltip(tooltip).into_any_element()
        }));
        // Its open pull request, else its merged one (#968 once merged).
        let pr = self
            .pr_marker("top-pr", checkout, true, cx)
            .or_else(|| self.merged_marker("top-pr", checkout, cx))
            .map(|(marker, _)| marker.flex_none().mr_1().into_any_element());
        (parts, pr)
    }

    /// With a custom title bar, the system no longer zooms on double-click: the parts that move the window
    /// do, its controls do not. A `mouse` request's is only counted: it would zoom the real window.
    fn bar_press(&mut self, e: &MouseDownEvent, window: &Window) {
        if e.click_count != 2 || self.bar_held || self.on_bar_control(e.position) {
            return;
        }
        match self.injected {
            true => self.bar_zooms += 1,
            false => window.titlebar_double_click(),
        }
    }

    fn on_bar_control(&self, at: gpui::Point<Pixels>) -> bool {
        let held = bar_controls(&self.controls, self.chip_line.get(), self.title_held.get());
        held.iter().any(|b| b.contains(&at))
    }

    /// A press on a control in the title bar never moves the window. Laid out last: where each is, the
    /// ones over the row too (a menu, the bug report's), is known.
    fn hold_bar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (controls, chip_line) = (self.controls.clone(), self.chip_line.clone());
        let (title, bug) = (self.title_held.get(), self.model.bug.is_some());
        let hold = move |_, window: &mut Window, _: &mut App| {
            let held = bar_controls(&controls, chip_line.get(), title);
            let mut rects: Vec<_> = held.into_iter().map(|b| rect(b).map(f64::from)).collect();
            // A bug report's box is drawn from anywhere.
            if bug {
                rects = vec![[0., 0., f32::from(window.viewport_size().width).into(), TOP_BAR.into()]];
            }
            if let Some(view) = ns_view(window) {
                // SAFETY: GPUI's own view, on the main thread.
                unsafe { ottospace_mac::window::hold_titlebar(view, &rects) };
            }
        };
        // A first press on what covers the root (a menu, the bug report) is seen here alone: it may close
        // that, and leave its second press on the bar.
        let workspace = cx.weak_entity();
        let listen = move |_, _, window: &mut Window, _: &mut App| {
            window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.click_count == 1 {
                    let _ = workspace.update(cx, |this, _| this.bar_held = this.on_bar_control(event.position));
                }
            });
        };
        canvas(hold, listen).absolute().size_0()
    }

    /// Comment, then new tab and split buttons: a new empty tab, or the picker for that split. Then Fill the
    /// Whole Display, its arrows out while off and in while on.
    fn render_top_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let code = self.render_code_button(cx);
        // Each the same: an icon, its sneak label, its tip.
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        // Its key, which sneak mode shows in place of letters.
        let key = |action: &dyn gpui::Action| commands::action_key(&keymap, action).map(Shortcut::Key);
        let button = |id: ElementId,
                      icon: &'static str,
                      name: String,
                      tip: &'static str,
                      key: Option<Shortcut>,
                      lit: bool| {
            div()
                .id(id)
                .w(px(28.))
                .h(px(22.))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::SELECTED)))
                .child(svg().path(icon).size(px(16.)).text_color(rgb(if lit { theme::PRIMARY } else { theme::MUTED })))
                .child(self.controls.mark_key(format!("top:{name}"), key))
                .tooltip(move |_, cx| AnyView::from(cx.new(|_| Tooltip(tip.into()))))
        };
        // Comment mode: lit while on.
        let tip = "Comment on any window: file a task, or change an app of yours";
        let lit = self.model.comment.is_some();
        let comment = button("top-comment".into(), "icons/comment.svg", "comment".into(), tip, None, lit).on_click(
            cx.listener(|this, _, window, cx| {
                this.error = this.comment_start(this.input, false, window, cx).err();
                cx.notify();
            }),
        );
        let splits = SPLITS.iter().enumerate().map(|(i, (name, icon, tip, axis))| {
            let axis = *axis;
            let pick: &dyn gpui::Action = if axis == Axis::Right { &PickPane } else { &PickPaneDown };
            button(("split", i).into(), icon, name.to_string(), tip, key(pick), false)
                .on_click(cx.listener(move |this, _, window, cx| this.top_button(axis, window, cx)))
        });
        let on = self.model.fill_display;
        let tip = if on { "Back from the whole display  ⌃⌘F" } else { "Fill the whole display  ⌃⌘F" };
        let fill =
            button("fill-display".into(), FILL_ICONS[usize::from(on)], "fill".into(), tip, key(&FillDisplay), false)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.dispatch(Action::FillDisplay, this.input, window, cx);
                }));
        // Report a bug in ottospace: only while the settings name a checkout of it.
        let report = self.model.bug_icon().then(|| {
            let tip = "Report a bug in Taloplex  ⌃⌘B";
            button("report-bug".into(), BUG_ICON, "bug".into(), tip, key(&ReportBug), false).on_click(cx.listener(
                |this, _, window, cx| {
                    this.error = this.bug_start(this.input, window, cx).err();
                    cx.notify();
                },
            ))
        });
        div()
            .flex_none()
            .ml_auto()
            .mr_2()
            .flex()
            .items_center()
            .gap_1()
            .children(code)
            .child(comment)
            .children(splits)
            .child(fill)
            .children(report)
    }

    /// The tab row shows: two tabs or more, or one whose name is being typed (Rename Tab).
    fn space_tabs_shown(&self) -> bool {
        let renaming = matches!(self.model.inline_input, Some(InlineInput::Tab { .. }));
        self.model.space_tabs(self.model.space()).len() >= 2 || renaming
    }

    /// The second row: the selected space's tabs, only while it has more than one. The one on
    /// show is underlined in the space's colour. A tab drags onto another tab or a space.
    fn render_space_tabs(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let of = self.model.space().clone();
        let places = self.model.space_tabs(&of);
        if !self.space_tabs_shown() {
            // Back on this row (e.g. from Home), its tab on show scrolls into view again.
            self.tabs_shown.set(None);
            return None;
        }
        let colour = self.space_colour(&of);
        let chip = self.agent_chip(SPACE_TABS, None, cx);
        let dots = self.model.listen_dots();
        // The tab on show scrolls into view once, when it changes: a scroll may move it out again.
        // Asked after the row's layout: `scroll_to_item` reads the row's bounds of the frame before.
        let main = self.model.active;
        let at = places.iter().position(|place| *place == main);
        let on_show = at.and_then(|_| self.model.tabs.get(main)).map(|tab| tab.id);
        let changed = self.tabs_shown.replace(on_show) != on_show;
        let follow = at.filter(|_| changed).map(|at| {
            let handle = self.tabs_scroll.clone();
            let ask = move |_, window: &mut Window, _: &mut App| {
                handle.scroll_to_item(at);
                window.request_animation_frame();
            };
            canvas(ask, |_, _, _, _| {}).absolute().size_0()
        });
        let tabs = places
            .into_iter()
            .enumerate()
            .filter_map(|(n, place)| Some((n, place, self.model.tabs.get(place)?)))
            .map(|(n, place, tab)| {
                let (active, id) = (place == main, tab.id);
                let title = SharedString::from(tab.title.clone());
                // Its name being typed: the field in its title's place, and no drag (a drag selects text).
                let renaming = matches!(&self.model.inline_input, Some(InlineInput::Tab { tab, .. }) if *tab == id);
                div()
                    .id(("tab", tab.id))
                    // A pane dropped on a tab moves there; a tab dropped on one goes before it.
                    .drag_over::<DraggedPane>(|style, _, _, _| style.bg(rgb(theme::SELECTED)))
                    .drag_over::<DraggedTab>(|style, _, _, _| style.bg(rgb(theme::SELECTED)))
                    .on_drop(cx.listener(move |this, dragged: &DraggedTab, window, cx| {
                        // Dropped on itself: a click that moved a few points (GPUI drags past 2).
                        if dragged.0 == id {
                            return this.select_tab(id, window, cx);
                        }
                        let at = TabAt::Before(id);
                        this.dispatch(Action::TabPlace { tab: Some(dragged.0), at }, this.input, window, cx);
                    }))
                    .when(!renaming, |d| {
                        d.on_drag(DraggedTab(id), move |_, offset, _, cx| {
                            cx.new(|_| DragChip { label: title.clone(), offset })
                        })
                    })
                    .on_drop(cx.listener(move |this, dragged: &DraggedPane, window, cx| {
                        this.dispatch(Action::MovePane { pane: Some(dragged.0), tab: place }, this.input, window, cx);
                    }))
                    .relative()
                    .h_full()
                    .min_w(px(MIN_TAB))
                    // Room for the name being typed: a narrow tab cut it (shots).
                    .when(renaming, |d| d.min_w(px(MAX_SPACE)))
                    .max_w(px(MAX_SPACE))
                    // At its narrowest it clips, never paints over the next tab.
                    .overflow_hidden()
                    .pl_3()
                    .pr_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .when(active, |d| {
                        let line = div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(rgb(colour));
                        d.text_color(rgb(theme::TEXT)).child(line)
                    })
                    // A tab not on show sits below the one that is.
                    .when(!active, |d| d.child(inner_shade(false, 6.)))
                    .hover(|s| s.text_color(rgb(theme::TEXT)))
                    .child(shown_mark(&self.marks, Mark::Tab(place)))
                    // The pane being heard is in this tab, on show or not.
                    .children(
                        dots.contains(&ottospace_core::listen::Dot::Tab(id))
                            .then(|| self.off_show_dot(format!("listen-dot:tab:{id}"), cx).top(px(6.)).left(px(3.))),
                    )
                    .child(match renaming {
                        true => div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(theme::MARK))
                            .child(self.render_field("name", cx)),
                        false => cut_text(tab.title.clone()).flex_1(),
                    })
                    // ⌘1–9 select the first nine (`SelectVisibleTab`).
                    .child(self.controls.mark_key(format!("tab:{}", tab.id), number_key(Binding::TabNumber, n + 1)))
                    .child(
                        div()
                            .id(("tab-close", tab.id))
                            .flex_none()
                            .px_1()
                            .rounded_sm()
                            .hover(|s| s.bg(rgb(theme::SELECTED)).text_color(rgb(theme::ERROR)))
                            .child("×")
                            .child(self.controls.mark(format!("tab-close:{}", tab.id)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                // Do not also select the tab that is going away.
                                cx.stop_propagation();
                                this.close_tab(id, window, cx);
                            })),
                    )
                    // A right click: its menu at the pointer (Rename, Close).
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_row_menu_at(MenuOf::Tab(id), e.position, window, cx);
                        }),
                    )
                    // A double-click on it: its name typed in place.
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| match e.click_count() {
                        _ if renaming => {}
                        2 => drop(this.dispatch(Action::TabEdit { tab: Some(id) }, this.input, window, cx)),
                        _ => this.select_tab(id, window, cx),
                    }))
            });
        // Tabs past the row's width scroll across, under the overflow motif.
        let row = div()
            .id("tabs")
            .flex_shrink()
            .min_w_0()
            .h_full()
            .flex()
            .overflow_x_scroll()
            .track_scroll(&self.tabs_scroll)
            .children(tabs);
        Some(
            div()
                .h(px(SPACE_TABS))
                .flex_none()
                .flex()
                .border_b_1()
                .border_color(rgb(theme::BORDER))
                .text_xs()
                .text_color(rgb(theme::MUTED))
                .overflow_hidden()
                .child(self.bars.tracked_row("tabs", row, &self.tabs_scroll, theme::BACKGROUND))
                .children(follow)
                // The agent chip, in the room the tabs leave, at least its badge's: over the row's end.
                .relative()
                .children(chip.map(|(badge, whole)| {
                    div().relative().flex_1().min_w(px(self.chip_badge())).h_full().flex().child(badge).child(whole)
                })),
        )
    }

    /// Bottom bar: who has the keyboard when it is not normal, and what needs saying.
    fn render_status(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = theme::accent(self.model.mode());
        // Name the return key only if it works: a wrong hint strands the user in the app.
        let app_hint = match return_keys() {
            Some(keys) => format!("{keys} returns"),
            None => "click to return".to_string(),
        };
        let (mode, hint) = match self.model.mode() {
            // A key, not the key list: ⌘/ shows the keys of every mode. A mode you can be in by
            // accident names its way out. A word only where nothing else on screen shows where keys
            // go (a palette, a question, a field shows itself): else `RESTING_MODE`, dimmed, no chip.
            Mode::Normal
            | Mode::Pick
            | Mode::Palette
            | Mode::Clone
            | Mode::Inspect
            | Mode::Compose
            | Mode::Confirm
            | Mode::Annotate
            | Mode::Card
            | Mode::Code
            | Mode::Talk => ("", ""),
            Mode::App => ("APP", app_hint.as_str()),
            Mode::Visual => ("SELECT", "esc"),
            Mode::List => ("LIST", "esc"),
            // Sneak turned the overlay off, and it stays off: say how to get it back.
            Mode::Sneak if self.model.sneak.as_ref().is_some_and(|sneak| sneak.hid_overlay) => {
                ("", "esc · ⌘⌃A overlay")
            }
            Mode::Sneak => ("", "esc"),
            Mode::Inline => match self.model.inline_input {
                None
                | Some(
                    InlineInput::Workbook { .. }
                    | InlineInput::Tab { .. }
                    | InlineInput::Task { .. }
                    // Its box says its keys (`compose_tip`).
                    | InlineInput::Name { .. },
                ) => ("", ""),
                Some(InlineInput::Worktree { .. }) => ("", "↵ add · esc cancels"),
                Some(InlineInput::File { .. }) => ("", "↵ done · esc cancels"),
                Some(InlineInput::Project { set: Some(_), .. }) => ("", "↵ set · esc cancels"),
                Some(InlineInput::Project { .. }) => ("", "↵ make · esc cancels"),
                Some(InlineInput::Todo { .. }) => ("", "↵ add, then the next · esc ends"),
                Some(InlineInput::Address { .. }) => ("", "↵ go · esc cancels"),
                Some(InlineInput::Rename { .. }) => ("", "↵ rename everywhere · esc cancels"),
                Some(InlineInput::Own { ref offer, .. }) => match offer.input.as_ref().is_some_and(|input| input.again) {
                    true => ("", "↵ add, then the next · esc ends"),
                    false => ("", "↵ done · esc cancels"),
                },
                Some(InlineInput::Packet { back: Some(_), .. }) => ("", "↵ send back · esc cancels"),
                Some(InlineInput::Packet { .. }) => ("", "↵ add, then the next · esc ends"),
                Some(InlineInput::Board { .. }) => ("", "↵ leave it, then the next · ⇧↵ new line · esc ends"),
                Some(InlineInput::Comment { .. }) if self.model.edits_comment() => ("COMMENT", "⌃G back to its field"),
                Some(InlineInput::Comment { to: ottospace_core::model::threads::Audience::Agent, .. }) => {
                    ("COMMENT", "↵ keep · ⌘↵ send · ⇥ who sees it · esc cancels")
                }
                Some(InlineInput::Comment { .. }) => ("COMMENT", "↵ keep · ⇥ who sees it · esc cancels"),
                Some(InlineInput::Design { .. }) => {
                    ("DESIGN", "↵ send · ⌘Z undo · ⌘↵ keep · esc leaves, the draft waits")
                }
            },
        };
        let hint = match self.sneak_app_hint() {
            Some(app) => format!("{hint} · {app}"),
            None => hint.to_string(),
        };
        // After a capture from a live app, with the draft gone: the way back to that app.
        let back = self.model.back_to.filter(|_| self.model.capture.is_none()).and_then(|pane| {
            let Kind::App { name, .. } = &self.model.pane(pane)?.kind else { return None };
            Some(format!("↩ back to {name}"))
        });
        // "Copied 3 lines", from anywhere: the status bar says each copy and paste.
        let clip = self.model.clip.as_ref().filter(|clip| clip.shows(now_ms())).map(|clip| clip.text.clone());
        // Past a diff's last change: the file the same keys go to.
        let past = self.model.viewer_past().map(|(forward, path)| {
            format!("{} again: {}", if forward { "]c" } else { "[c" }, viewer::name_and_dir(&path).0)
        });
        // At moved code: where `go` goes.
        let moved = self.model.viewer_moved().map(|(file, line)| match file {
            Some(path) => format!("go: {}", viewer::name_and_dir(path).0),
            None => format!("go: line {line}"),
        });
        let pending = self
            .model
            .viewer_pending()
            .or(past)
            .or(moved)
            .or_else(|| self.model.explorer_pending())
            .or_else(|| self.review_hint());
        // What the middle keeps whole (the hint is cut): the room left is the segments'.
        let listening = self.dictate_status_text();
        let kept = [back.as_deref(), clip.as_deref(), pending.as_deref(), listening.as_deref()];
        // The mode's slot, at the far left: as wide as the longest word, so nothing moves when a mode comes or goes.
        let widest = MODE_WORDS.iter().chain([&mode, &RESTING_MODE]).map(|word| status_bar::width(window, word));
        let slot = widest.fold(0., f32::max) + 2. * theme::SPACE_2;
        let middle = kept.iter().flatten().map(|text| status_bar::width(window, text) + 12.).sum::<f32>() + slot + 12.;
        let segments = self.status_segments(middle, window, cx);
        self.status_fit.set(segments.fit);
        div()
            .h(px(STATUS_BAR))
            .px_2()
            .flex()
            .items_center()
            .gap_3()
            .bg(rgb(theme::BACKGROUND))
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .relative()
            .child(mark(&self.marks, Mark::Status))
            // Who has the keyboard: the mode's block, or NORMAL dimmed. It takes no click.
            .child(
                div().flex_none().w(px(slot)).flex().child(match mode.is_empty() {
                    true => div()
                        .px(px(theme::SPACE_2))
                        .child(RESTING_MODE)
                        .relative()
                        .child(mark(&self.marks, Mark::StatusResting)),
                    false => {
                        ui::pill(mode, ui::Pill::Mode(color)).relative().child(mark(&self.marks, Mark::StatusMode))
                    }
                }),
            )
            // Where you are: the focused pane's folder and branch, or its app.
            .children(segments.place)
            .children(segments.language)
            // Its conversation's usage limits.
            .children(segments.limits)
            // The middle: what the mode says, and short messages. Its hover names the build.
            .child(
                div()
                    .id("status-space")
                    .flex_1()
                    .min_w_0()
                    // A long `↩ back to …` is clipped: it never spills over, or takes clicks of, the mode's slot.
                    .overflow_hidden()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .tooltip(|_, cx| {
                        let (commit, date) = (option_env!("OTTOSPACE_COMMIT"), option_env!("OTTOSPACE_BUILD_DATE"));
                        AnyView::from(cx.new(|_| Tooltip(version_line(env!("CARGO_PKG_VERSION"), commit, date).into())))
                    })
                    .child(cut_text(hint))
                    .children(self.dictate_status())
                    // A count or `g` typed in the viewer, waiting for its move (`10j`).
                    .children(pending.map(|typed| div().flex_none().text_color(rgb(theme::TEXT)).child(typed)))
                    .children(back.map(|text| {
                        let back =
                            div().id("status-back").relative().flex_none().cursor_pointer().text_color(rgb(theme::APP));
                        back.child(text)
                            .child(self.controls.mark("draft:back"))
                            .on_click(cx.listener(|this, _, window, cx| this.click_capture("back", window, cx)))
                    }))
                    .children(clip.map(|clip| div().flex_none().text_color(rgb(theme::PRIMARY)).child(clip))),
            )
            // The user's own items, the Mac's load, what's next, and who's working.
            .children(segments.items)
            .children(segments.usage)
            .children(segments.meeting)
            .children(segments.pages)
            .child(div().flex_none().w(px(1.)).h(px(14.)).bg(rgb(theme::BORDER)))
            .child(segments.agents)
            .child(segments.notices)
            .child(segments.call)
            .child(segments.awake)
            .child(segments.apps)
            // Over the words too.
            .children(self.all_clear_sweep())
    }
}

/// A terminal's header: its directory's last segment (`~` for home), then the program in front
/// of the shell, if any: `app-api · cargo test`. Nothing read: empty.
fn terminal_title(cwd: Option<&str>, program: Option<&str>, home: Option<&str>) -> String {
    let dir = cwd.map(|cwd| match std::path::Path::new(cwd).file_name() {
        _ if Some(cwd) == home => "~".to_string(),
        Some(name) => name.to_string_lossy().into_owned(),
        None => cwd.to_string(),
    });
    dir.into_iter().chain(program.map(str::to_string)).collect::<Vec<_>>().join(" · ")
}

/// A task's priority and title (its name: the user's, or with `named`, `task_names` on, the summarizer's), as cells of a row.
fn task_title_cells(task: &Task, named: bool) -> impl Iterator<Item = Div> {
    // P1 in red, P2 in plain text; P3, the default, unsaid; lower ones dimmed, title too.
    let color = match task.priority {
        1 => Some(theme::ERROR),
        2 => Some(theme::TEXT),
        3 => None,
        _ => Some(theme::MUTED),
    };
    let label = color.map(|c| div().flex_none().text_xs().text_color(rgb(c)).child(format!("P{}", task.priority)));
    let title = cut_text(task.shown_name(named).to_string()).flex_1();
    label.into_iter().chain([title.when(task.priority > 3, |d| d.text_color(rgb(theme::MUTED)))])
}

/// A task's tags as a cell at the end of its row, no wider than `width`. No tags: no cell.
fn task_tags_cell(tags: String, width: f32) -> Option<Div> {
    let cell = div().flex_none().max_w(px(width)).truncate().text_xs().text_color(rgb(theme::MUTED));
    Some(tags).filter(|tags| !tags.is_empty()).map(|tags| cell.child(tags))
}

/// A click that shows a task's tabs.
fn open_task(id: TaskId, cx: &mut Context<Workspace>) -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
    Box::new(cx.listener(move |this, _, window, cx| {
        // The user's click is the one verb: its conversation. A client's shows its tabs, as
        // its `task_open` does: only the user starts an agent.
        let action = if this.input == Origin::User { Action::TaskTalk { id } } else { Action::TaskGo { id: Some(id) } };
        this.dispatch(action, this.input, window, cx);
        cx.notify();
    }))
}

/// The shadow a side zone `width` points wide casts onto the workspace: from its inner edge,
/// to the right for the left zone (`left`), to the left for the right zone.
fn zone_shadow(width: f32, left: bool) -> Div {
    // Below the title strip, which is higher: no shadow falls on it, and none doubles at its corners.
    let edge = div().absolute().top(px(TOP_BAR)).bottom_0().w(px(1.));
    let edge = if left { edge.left(px(width - 1.)) } else { edge.right(px(width - 1.)) };
    edge.shadow(side_shadow(left))
}

/// A side's shadow onto the workspace: to the right from the left side (`left`), else to the left.
fn side_shadow(left: bool) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: crate::look::veil().opacity(0.65),
        offset: point(px(if left { 8. } else { -8. }), px(0.)),
        blur_radius: px(16.),
        spread_radius: px(-6.),
    }]
}

/// The title strip's shadow, down onto everything under it.
fn title_shadow() -> Div {
    div().absolute().left_0().top(px(TOP_BAR - 1.)).w_full().h(px(1.)).shadow(vec![BoxShadow {
        color: crate::look::veil().opacity(0.7),
        offset: point(px(0.), px(8.)),
        blur_radius: px(14.),
        spread_radius: px(-8.),
    }])
}

/// The shadow cast into a box from its top (`top`) or bottom edge, `depth` points deep: the box
/// sits below its edge. It takes no room and no clicks; the box is `relative`.
pub(crate) fn inner_shade(top: bool, depth: f32) -> Div {
    shade(top, depth, 0.6)
}

/// `inner_shade`, `strength` its darkest opacity: a well's is softer.
pub(crate) fn shade(top: bool, depth: f32, strength: f32) -> Div {
    let (dark, clear) = (crate::look::veil().opacity(strength), crate::look::veil().opacity(0.));
    let (from, to) = if top { (dark, clear) } else { (clear, dark) };
    let shade = gpui::linear_gradient(180., gpui::linear_color_stop(from, 0.), gpui::linear_color_stop(to, 1.));
    let edge = div().absolute().left_0().right_0().h(px(depth)).bg(shade);
    if top { edge.top_0() } else { edge.bottom_0() }
}

/// A row of an open sidebar group, in the group's well: a little darker than the section (`WELL`)
/// and across its padding, a soft shadow at the well's top (`first`) and bottom (`last`). Each row
/// stays a child of the list, so list mode still scrolls to it; it covers the list's `gap` above it.
/// Not Calendar's rows: they sit level, as Workspaces' do, a list of the day, not an opened-up group.
pub(crate) fn in_well(row: impl IntoElement, first: bool, last: bool, gap: f32) -> Div {
    const PAD: f32 = 8.; // the list's padding (`p_2`)
    const RIM: f32 = 6.; // the well's own room at its top and bottom, as deep as its shadows
    div()
        .flex_none()
        .relative()
        .mx(px(-PAD))
        .px(px(PAD))
        .bg(rgb(theme::WELL))
        .when(!first, |d| d.mt(px(-gap)).pt(px(gap)))
        .when(first, |d| d.pt(px(RIM)))
        .when(last, |d| d.pb(px(RIM)))
        .child(row)
        .when(first, |d| d.child(shade(true, RIM, 0.35)))
        .when(last, |d| d.child(shade(false, RIM, 0.35)))
}

/// `rows` of an open group, each in its well (`in_well`).
pub(crate) fn well(rows: Vec<AnyElement>, gap: f32) -> impl Iterator<Item = AnyElement> {
    let last = rows.len().saturating_sub(1);
    rows.into_iter().enumerate().map(move |(at, row)| in_well(row, at == 0, at == last, gap).into_any_element())
}

/// A row's height in a sidebar section (`sidebar_row`).
pub(crate) const ROW: f32 = 28.;
const TASK_LINE: f32 = 18.;

/// A row of a sidebar section, one grammar in each: `ROW` points, a leading mark that carries the
/// state's colour, the title cut with "…", one muted detail at the right, its actions on hover.
/// No outline at rest, so a long list stays quiet; hover and list mode's selection fill it.
pub(crate) fn sidebar_row(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    ui::list_row(id, ui::Row::Normal, ui::State::focus(selected))
}

/// A row's muted detail at its right: `4m`, `09:00`, `2 tabs`.
pub(crate) fn row_meta(text: impl Into<SharedString>) -> Div {
    div().flex_none().text_xs().text_color(rgb(theme::MUTED)).child(text.into())
}

/// A row under a heading (a repository's checkout): no outline at rest, so a long list stays
/// quiet. Hover and selection mark it.
fn list_row(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    ui::list_row(id, ui::Row::Dim, ui::State::focus(selected))
}

/// Each terminal pane with an agent runner in front of its shell: the first process found from
/// the foreground job's leader, at most three levels down, whose program is a runner's (`RunnerId::of_program`).
fn pane_runners(terminals: &HashMap<PaneId, Terminal>) -> Vec<sessions::PaneProc> {
    use ottospace_mac::process;
    let mut found = Vec::new();
    for (pane, terminal) in terminals {
        let mut queue: Vec<(i32, u32)> = terminal.front_pid().map(|pid| (pid, 0)).into_iter().collect();
        while let Some((pid, depth)) = queue.pop() {
            let arg0 = process::args(pid).and_then(|args| args.into_iter().next());
            if let Some(runner) = arg0.as_deref().and_then(ottospace_core::runner::RunnerId::of_program) {
                found.extend(process::cwd(pid).map(|cwd| (*pane, runner, pid as u32, PathBuf::from(cwd))));
                break;
            }
            if depth < 3 {
                queue.extend(process::children(pid).into_iter().map(|child| (child, depth + 1)));
            }
        }
    }
    found
}

/// The local date of `now` (ms), as days since 1970-01-01, by the system's time zone now: what
/// the week's focus counts weeks by.
fn local_days(now: u64) -> i64 {
    ((now / 1_000) as i64 + crate::calendar::zone_offset(now)).div_euclid(86_400)
}

/// The time now, in milliseconds since 1970. The core has no clock: actions carry this.
/// When the local day of `now` began (milliseconds since 1970), by the system's time zone: with
/// the offset at that midnight, not now's, so a clock change during the day does not move it.
fn day_start(now: u64) -> u64 {
    use core_foundation::date::CFDate;
    use core_foundation::timezone::CFTimeZone;
    const SINCE_2001: f64 = 978_307_200.;
    let zone = CFTimeZone::system();
    let offset_at = |ms: i64| (zone.seconds_from_gmt(CFDate::new(ms as f64 / 1000. - SINCE_2001)) * 1000.) as i64;
    midnight_of(now, offset_at)
}

/// `day_start` with the zone's offset at a time (`offset_at`, in milliseconds). The date is
/// now's, by now's offset; only the offset is midnight's. e.g. 23:30 on the day clocks went back
/// is of that day, not the next.
fn midnight_of(now: u64, offset_at: impl Fn(i64) -> i64) -> u64 {
    let now_offset = offset_at(now as i64);
    let local = now as i64 + now_offset;
    let date = local - local.rem_euclid(86_400_000);
    (date - offset_at(date - now_offset)).max(0) as u64
}

/// The opacity of a working space's mark now: 1 to 0.4 and back every 2.4 s. None under Reduce
/// Motion: it stays lit. A test run's stays at 0.7, so its pictures repeat.
fn space_breath(calm: bool) -> Option<f32> {
    const PERIOD: u64 = 2_400;
    let turn = (now_ms() % PERIOD) as f32 / PERIOD as f32;
    let still = std::env::var_os("OTTOSPACE_E2E").is_some();
    (!calm).then(|| if still { 0.7 } else { ui::breath(turn) })
}

/// Dropped files' names as text, and how many were not text (not UTF-8).
fn dropped_names(paths: &[PathBuf]) -> (Vec<String>, usize) {
    let named: Vec<String> = paths.iter().filter_map(|path| path.to_str().map(str::to_string)).collect();
    let unreadable = paths.len() - named.len();
    (named, unreadable)
}

fn now_ms() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The main loop's clock (`cadence`): ms since it was first read. Monotonic, unlike `now_ms`.
pub(crate) fn loop_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Ready when `timer` is, or sooner when something posts a wakeup.
async fn woken_or(mut timer: gpui::Task<()>) {
    let mut woken = ottospace_mac::wake::woken();
    std::future::poll_fn(|cx| {
        let woke = std::pin::Pin::new(&mut woken).poll(cx).is_ready();
        if woke || std::pin::Pin::new(&mut timer).poll(cx).is_ready() {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await
}

/// A key's modifiers as the core names them.
fn mods(m: gpui::Modifiers) -> Mods {
    Mods { ctrl: m.control, alt: m.alt, shift: m.shift, cmd: m.platform }
}

/// One line of `text`, cut with "…" where it does not fit. GPUI 0.2.2 keeps a text's first
/// measure, which for a flex item has no width: laid over a box of the row's height, it has one.
/// The box is as wide as the whole text, drawn clear, so it may shrink to fit as well as grow.
/// `title`, else the word for `kind`: what names a pane where a word must.
fn label_of(kind: &Kind, title: String) -> SharedString {
    match kind {
        _ if !title.is_empty() => title.into(),
        Kind::App { name, .. } => name.clone().into(),
        Kind::Terminal => "Terminal".into(),
        Kind::Empty => "Empty pane".into(),
        Kind::Slot { name, .. } => format!("Slot · {name}").into(),
        Kind::File { .. } => "File".into(),
        Kind::Explorer { .. } => "Explorer".into(),
        Kind::Review { .. } => "Review".into(),
        Kind::Web { .. } => "Web".into(),
        Kind::WebTools { .. } => "DevTools".into(),
        Kind::Page { .. } => "Page".into(),
        Kind::Conversation { .. } => "Conversation".into(),
        Kind::Inspector { .. } => "Inspector".into(),
        Kind::City => "City".into(),
    }
}

/// A drag of pane `id` by its header or its tab: the drop zone it starts over noted (the move that
/// starts it is already over a pane, and `on_drag_move` saw it before the drag began), its chip.
pub(crate) fn pane_drag(
    workspace: gpui::WeakEntity<Workspace>,
    id: PaneId,
    label: SharedString,
) -> impl Fn(&DraggedPane, gpui::Point<Pixels>, &mut Window, &mut App) -> gpui::Entity<DragChip> + 'static {
    move |_, offset, window, cx| {
        let at = window.mouse_position();
        let _ = workspace.update(cx, |this, cx| this.pane_drag_move(id, at, window, cx));
        cx.new(|_| DragChip { label: label.clone(), offset })
    }
}

pub(crate) fn cut_text(text: impl Into<SharedString>) -> Div {
    // One line, as the cut shows: a line break would make the box taller and hide what follows it.
    let text: SharedString = text.into();
    let text: SharedString = if text.contains('\n') { text.replace('\n', " ").into() } else { text };
    cut_over(text.clone(), text)
}

/// `cut_text` of one line, its letters drawn by `over` (the same text, styled: `ui::shimmer`).
pub(crate) fn cut_over(text: SharedString, over: impl IntoElement) -> Div {
    let room = div().flex().pr(px(1.)).child(Room(text));
    let over = div().absolute().inset_0().truncate().child(over);
    div().relative().min_w_0().overflow_hidden().child(room).child(over)
}

/// `cut_text`'s room: its letters' widths added up unkerned, as GPUI's cut adds them, so a text
/// that fits is never cut (`ToTo`, emoji, accents); and no less than the text as shaped, which a
/// pair can widen (`_j`). Rounded up once: a text per letter rounded each, a point more a letter at
/// most (`notes · 2` vs `flow-workbench   · 2`).
struct Room(SharedString);

impl IntoElement for Room {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Room {
    /// The text's shaped width.
    type RequestLayoutState = Pixels;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Pixels) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let width =
            |piece: &str| window.text_system().layout_line(piece, font_size, &[style.to_run(piece.len())], None).width;
        // Past `EACH` letters, the rest in one piece: it is cut anyway.
        const EACH: usize = 128;
        let text = &self.0;
        let split = text.char_indices().nth(EACH).map_or(text.len(), |(at, _)| at);
        let letters = text[..split].chars().fold(px(0.), |sum, c| sum + width(c.encode_utf8(&mut [0; 4])));
        let rest = if split < text.len() { width(&text[split..]) } else { px(0.) };
        let shaped = width(text);
        let mut layout = gpui::Style::default();
        // As tall as a text's line: unrounded (`window.line_height()` rounds, and moved rows' words).
        let tall = style.line_height.to_pixels(font_size.into(), window.rem_size());
        layout.size = size((letters + rest).max(shaped).ceil(), tall).map(Into::into);
        (window.request_layout(layout, [], cx), shaped)
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        shaped: &mut Pixels,
        _: &mut Window,
        _: &mut App,
    ) {
        if std::env::var_os("OTTOSPACE_E2E").is_some() {
            CUT_TEXTS.with_borrow_mut(|cuts| cuts.push((self.0.clone(), bounds, *shaped)));
        }
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Pixels,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

thread_local! {
    /// Test runs only: each text `cut_text` laid out this frame, its room's bounds, its shaped width.
    static CUT_TEXTS: RefCell<Vec<(SharedString, Bounds<Pixels>, Pixels)>> = RefCell::default();
}

/// A test run's `cut_text` of `text` drawn within `within`: its `room` (rect) and its shaped
/// width (`drawn`, unrounded). Null outside a test run.
fn cut_drawn(text: &str, within: Option<Bounds<Pixels>>) -> serde_json::Value {
    let within = within.filter(|_| std::env::var_os("OTTOSPACE_E2E").is_some());
    let Some(within) = within else { return serde_json::Value::Null };
    CUT_TEXTS.with_borrow(|cuts| {
        let found = cuts.iter().find(|(cut, room, _)| cut == text && within.contains(&room.origin));
        found.map_or(
            serde_json::Value::Null,
            |(_, room, drawn)| serde_json::json!({"room": rect(*room), "drawn": f32::from(*drawn)}),
        )
    })
}

/// A row of a secondary-bar list. A button at rest: its outline shows. Hover lifts it.
/// `selected`: list mode's keys act on this row.
fn list_button(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    let lifted = BoxShadow {
        color: crate::look::veil().opacity(0.7),
        offset: point(px(0.), px(3.)),
        blur_radius: px(10.),
        spread_radius: px(0.),
    };
    div()
        .id(id)
        .px_2()
        .py_1()
        .flex()
        .items_center()
        .gap_2()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .text_sm()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(theme::SELECTED)).border_color(rgb(theme::BORDER_STRONG)).shadow(vec![lifted]))
        .when(selected, |row| row.bg(rgb(theme::SELECTED)).border_color(rgb(theme::LIST)))
        .children(ui::focus_probe(selected))
}

/// How long a hosted window may be gone while its app runs before its pane hears so: an app that
/// remakes a window opens the new one within it (the canary at once).
const REMADE_MS: u64 = 1_500;

/// True if the window rules (the user's, then the built-in ones) let this window be put in a pane.
fn window_managed(window: &ax::Window) -> bool {
    with_facts(window, |facts| rules::manages(&config::live().windows, facts))
}

/// Where a new window of a hosted app goes and why, by the window rules and its `shape`; with its
/// bundle id, subrole (for the log), title and identifier (for a slot and the offer's chip).
fn window_decide(
    window: &ax::Window,
    shape: &rules::Shape,
) -> (rules::Decision, Option<String>, String, String, Option<String>) {
    with_facts(window, |facts| {
        let decided = rules::decide(&config::live().windows, facts, shape);
        let identifier = facts.identifier.map(String::from);
        (decided, facts.bundle.map(String::from), facts.subrole.to_string(), facts.title.to_string(), identifier)
    })
}

/// `judge` given what the window rules select by, read from the window.
fn with_facts<R>(window: &ax::Window, judge: impl FnOnce(&Facts) -> R) -> R {
    let (bundle, name) = ax::app_identity(window.pid());
    let (title, subrole) = (window.title().unwrap_or_default(), window.subrole().unwrap_or_default());
    let identifier = window.identifier();
    let facts = Facts {
        app: name.as_deref().unwrap_or_default(),
        bundle: bundle.as_deref(),
        title: &title,
        subrole: &subrole,
        identifier: identifier.as_deref(),
    };
    judge(&facts)
}

/// Apps that can be hosted right now. In a test run limited to one app, only that app.
fn running_apps(hosting: bool, only: Option<i32>) -> Vec<capture::App> {
    match (hosting, only) {
        (false, _) => Vec::new(),
        (true, Some(pid)) => {
            // One snapshot: with its real window count, or by name if no window of it counts yet.
            // Its `pid` that app's, whichever of its name came first; a second one only if the test named it.
            let only = |mut app: capture::App| {
                app.pids.retain(|p| *p == pid || Some(*p) == apps::host_beside());
                app.pids.contains(&pid).then_some(capture::App { pid, ..app })
            };
            let found: Vec<capture::App> = capture::apps().into_iter().filter_map(only).collect();
            let named = || capture::name_of(pid).map(|name| capture::App { name, pid, pids: vec![pid], windows: 1 });
            if found.is_empty() { named().into_iter().collect() } else { found }
        }
        (true, None) => capture::apps(),
    }
}

/// Covers the window's rounded corners (transparent, so black in the YUV stream) with the
/// background: a ring whose inner edge is the window's rounded outline (`bounds`), clipped to
/// the part of it that is drawn (`clip`).
/// `cropped`: the top corners went with the title bar, so only the bottom ones are masked.
fn paint_corner_mask(bounds: Bounds<Pixels>, clip: Bounds<Pixels>, radius: f64, cropped: bool, window: &mut Window) {
    if radius <= 0.0 {
        return;
    }
    let r = px(radius as f32);
    // Lifting the ring by r puts its rounded top edge above the clip.
    let lift = if cropped { r } else { px(0.) };
    let ring = Bounds { origin: bounds.origin - point(r, r + lift), size: bounds.size + size(r * 2., r * 2. + lift) };
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        window.paint_quad(quad(ring, r * 2., transparent_black(), r, rgb(theme::BACKGROUND), BorderStyle::Solid));
    });
}

/// What the picker's header says it opens: "Split right with".
fn picker_title(picker: &Picker) -> &'static str {
    match (picker.new_tab, picker.axis) {
        (true, _) => "New tab with",
        (false, Axis::Right) => "Split right with",
        (false, Axis::Down) => "Split down with",
    }
}

/// The window frame for pane content `rect` with a title bar of `crop` above it.
fn raised(rect: CGRect, crop: f64) -> CGRect {
    CGRect {
        origin: CGPoint::new(rect.origin.x, rect.origin.y - crop),
        size: CGSize::new(rect.size.width, rect.size.height + crop),
    }
}

/// The window's croppable title-bar height from AX (0: none or unreadable); see `titlebar::height`.
fn title_bar(window: &ax::Window) -> f64 {
    let rect = |r: CGRect| Rect {
        x: r.origin.x as f32,
        y: r.origin.y as f32,
        w: r.size.width as f32,
        h: r.size.height as f32,
    };
    let Some(frame) = window.frame() else { return 0.0 };
    let facts = TitleBar {
        window: rect(frame),
        close: window.part("AXCloseButton").map(rect),
        title: window.part("AXTitleUIElement").map(rect),
        toolbar: window.has_child("AXToolbar").unwrap_or(true),
    };
    titlebar::height(&facts) as f64
}

/// The part of an app pane's content `rect` on screen its window is sized to: while the window
/// fills its display (`keep`: what the bars leave), as `fill::app_rect` says.
fn pane_rect(rect: CGRect, keep: Option<ottospace_core::ax::Frame>, live: bool, crop: f64) -> CGRect {
    recovery::to_rect(fill::app_rect(recovery::to_frame(rect), keep, live, crop))
}

/// Where the window is, as last drawn: what puts its panes on screen.
#[derive(Clone, Copy)]
struct Geo {
    /// Its display's global origin: gpui window bounds are relative to the display.
    screen: CGPoint,
    frame: Bounds<Pixels>,
    titlebar: Pixels,
    scale: f64,
}

impl Geo {
    fn of(window: &Window, cx: &App) -> Geo {
        let screen = window.display(cx).map_or(CGPoint::ZERO, |d| display::bounds(d.id().into()).origin);
        let frame = window.bounds();
        let titlebar = frame.size.height - window.viewport_size().height;
        Geo { screen, frame, titlebar, scale: window.scale_factor() as f64 }
    }

    /// A pane body's rect (window-content coordinates) in global top-left screen coordinates.
    fn on_screen(&self, body: Bounds<Pixels>) -> CGRect {
        let x = self.screen.x + f32::from(self.frame.origin.x + body.origin.x) as f64;
        let y = self.screen.y + f32::from(self.frame.origin.y + self.titlebar + body.origin.y) as f64;
        CGRect { origin: CGPoint::new(x, y), size: to_cg(body.size) }
    }

    /// Lowest global y a raised live window may reach: the bottom of the window's top bar.
    fn top_limit(&self) -> f64 {
        self.on_screen(Bounds { origin: point(px(0.), px(TOP_BAR)), size: Size::default() }).origin.y
    }
}

/// A pane body's rect (window-content coordinates) in global top-left screen coordinates.
fn on_screen(body: Bounds<Pixels>, window: &Window, cx: &App) -> CGRect {
    Geo::of(window, cx).on_screen(body)
}

/// ottospace's own window, title bar too, in global top-left screen coordinates.
fn own_frame(window: &Window, cx: &App) -> CGRect {
    let size = window.bounds().size;
    on_screen(Bounds { origin: point(px(0.), window.viewport_size().height - size.height), size }, window, cx)
}

impl Workspace {
    /// The keys, actions and pointer handlers of the window's root.
    fn input_handlers(&self, root: Div, cx: &mut Context<Self>) -> Div {
        root.on_key_down(cx.listener(Self::key_down))
            // A key let go: the page with the keyboard hears it (`web::Pages::key`).
            .on_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, _, _| this.web_key_up(event)))
            // Esc during a divider drag puts it back, before a terminal or a box sees the key.
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape"
                    && (this.divider_escape(window, cx)
                        || this.city_escape(window, cx)
                        || this.city_spin_escape(window, cx)
                        || this.typing_escape(window, cx))
                {
                    cx.stop_propagation();
                }
            }))
            // A held modifier lights its caps in an empty tab's list.
            .on_modifiers_changed(cx.listener(|this, _, window, cx| {
                this.modifiers_changed(window, cx);
                let shown = this.model.drawn_panes();
                this.link_hover_at(window.mouse_position(), window.modifiers().platform, &shown, cx);
                // The box's outline follows ⌥ with the pointer still.
                this.compose_hover(this.hover_at, window.modifiers().alt, cx);
            }))
            .map(|root| self.command_actions(root, cx))
            // On the root, so a selection drag keeps going over other panes.
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                let shown = this.model.drawn_panes();
                this.mouse_move(e, &shown, cx);
                this.city_hover(e.position, window, cx);
                this.city_drag_move(e, window, cx);
                this.floor_drag_move(e, window, cx);
                this.annotate_move(e, window, cx);
                this.bug_move(e, window, cx);
            }))
            .on_drag_move(cx.listener(|this, e: &gpui::DragMoveEvent<DraggedPane>, window, cx| {
                this.pane_drag_move(e.drag(cx).0, e.event.position, window, cx);
            }))
            .on_drag_move(cx.listener(|this, e: &gpui::DragMoveEvent<reorder::DraggedItem>, window, cx| {
                let item = e.drag(cx).item.clone();
                this.reorder_moved(&item, e.event.position, window, cx);
            }))
            .on_drag_move(cx.listener(|this, e: &gpui::DragMoveEvent<talk::DraggedEdge>, window, cx| {
                this.drawer_edge_moved(f32::from(e.event.position.x), window, cx);
            }))
            .on_drag_move(cx.listener(|this, e: &gpui::DragMoveEvent<DraggedSidebarEdge>, window, cx| {
                this.sidebar_edge_moved(f32::from(e.event.position.x), window, cx);
            }))
            // A release ends the drag, so a later drag elsewhere does not extend this selection.
            // The user's release also ends a `mouse` request's hold.
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseUpEvent, window, cx| {
                    this.terminal_release(Button::Left, Some(e.position), e.modifiers);
                    (this.dragging, this.held) = (None, false);
                    // A reorder released anywhere but its list or row: put back.
                    this.reorder_cancel(window, cx);
                    this.annotate_release(e.position, window, cx);
                    this.bug_release(e.position, window, cx);
                    this.city_release(window, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, e: &gpui::MouseUpEvent, _, _| {
                    this.terminal_release(Button::Right, Some(e.position), e.modifiers)
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, e: &gpui::MouseUpEvent, _, _| {
                    this.terminal_release(Button::Middle, Some(e.position), e.modifiers)
                }),
            )
            .on_mouse_up(MouseButton::Middle, cx.listener(|this, _, window, cx| this.city_release(window, cx)))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(|this, _, window, cx| this.city_release(window, cx)))
            // Released outside the window: a reorder is put back too, and a program hears its release.
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseUpEvent, window, cx| {
                    this.terminal_release(Button::Left, None, e.modifiers);
                    this.city_release(window, cx);
                    this.reorder_cancel(window, cx)
                }),
            )
            // Any click leaves visual mode first, before the clicked element acts: visual mode has no
            // backdrop, and e.g. a click on an app pane must go live, not be replayed while blocked.
            .capture_any_mouse_down(cx.listener(Self::press_first))
            // Copy, in the menu too, only with something selected: in a field, else in the terminal;
            // a page's, always (its selection is Chromium's).
            .when(
                self.field_selected()
                    || self.chat_page_selected()
                    || self.copy_pane().is_some()
                    || self.model.viewer_copy().is_some()
                    || self.model.keyboard_web().is_some(),
                |d| d.on_action(cx.listener(|this, _: &CopySelection, window, cx| this.copy(window, cx))),
            )
            .on_action(cx.listener(|this, _: &PasteText, window, cx| this.paste(window, cx)))
            .on_action(cx.listener(|this, _: &Cut, window, cx| {
                if !this.web_edit(web::WebEdit::Cut) && !this.viewer_cut(window, cx) {
                    this.field_menu(edit::Key::Cut, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
                if !this.web_edit(web::WebEdit::SelectAll)
                    && !this.viewer_select_all(window, cx)
                    && !this.chat_page_select_all()
                {
                    this.field_menu(edit::Key::Edit(Edit::SelectAll), window, cx)
                }
            }))
            // ⌘Z and ⇧⌘Z: the field's, else in annotate mode what was drawn.
            .on_action(cx.listener(|this, _: &Undo, window, cx| {
                if !this.design_key(ottospace_core::model::design::DesignAct::Undo, window, cx)
                    && !this.web_edit(web::WebEdit::Undo)
                    && !this.annotate_step(Action::AnnotateUndo, window, cx)
                    && !this.viewer_undo(false, window, cx)
                {
                    this.field_menu(edit::Key::Edit(Edit::Undo), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Redo, window, cx| {
                if !this.web_edit(web::WebEdit::Redo)
                    && !this.annotate_step(Action::AnnotateRedo, window, cx)
                    && !this.viewer_undo(true, window, cx)
                {
                    this.field_menu(edit::Key::Edit(Edit::Redo), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CopyAsked, window, cx| {
                this.copy_answer_key(ottospace_core::copy_ask::Answer::Copy, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyAskedAlways, window, cx| {
                this.copy_answer_key(ottospace_core::copy_ask::Answer::Always, window, cx);
            }))
            .on_action(cx.listener(|this, _: &VisualMode, window, cx| {
                this.dispatch(Action::ToggleVisual, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ListMode, window, cx| {
                this.refresh_lists(cx);
                // The time, for the row it starts on (the Calendar's meeting that runs).
                this.dispatch(Action::Tick { now: now_ms() }, Origin::System, window, cx);
                this.dispatch(Action::FocusList, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SneakMode, window, cx| this.toggle_sneak(window, cx)))
            .on_action(cx.listener(|this, _: &NewTask, window, cx| this.new_task(window, cx)))
            .on_action(cx.listener(|this, _: &AddressKey, window, cx| match this.model.address_key(this.input) {
                Some(action) => drop(this.dispatch(action, this.input, window, cx)),
                None => cx.propagate(),
            }))
            .on_action(cx.listener(|this, _: &TalkFocus, window, cx| {
                let on = !this.model.talk.as_ref().is_some_and(|talk| talk.keys);
                this.dispatch(Action::TalkKeys { on }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TalkToggle, window, cx| {
                this.dispatch(Action::TalkToggle, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TalkWide, window, cx| this.drawer_pull(window, cx)))
            .on_action(cx.listener(|this, _: &SidebarToggle, window, cx| this.sidebar_toggle(window, cx)))
            .on_action(cx.listener(|this, _: &SidebarPin, window, cx| this.sidebar_pin(window, cx)))
            .on_action(cx.listener(|this, _: &DialToggle, window, cx| {
                this.dispatch(Action::DialToggle, this.input, window, cx);
            }))
            // ⌃G's, from the menu or the palette: the draft shown, or the new-task line, in the editor.
            .on_action(cx.listener(|this, _: &EditMessage, window, cx| {
                this.dispatch(Action::EditorOpen, this.input, window, cx);
            }))
            // The drawer's Stop, for the conversation it shows.
            .on_action(cx.listener(|this, _: &StopAgent, window, cx| {
                if let Some(id) = this.model.talk_lane() {
                    this.dispatch(Action::TaskStop { id }, this.input, window, cx);
                }
            }))
            // ⌘↵ is the new-task box's "start" while it has the keyboard; in a conversation, its Done;
            // its Start while never started (`start_key`); "send now" while there is one to send (`talk_sends`).
            .on_action(cx.listener(|this, _: &TalkGo, window, cx| {
                // ⌘↵ in Go to: the file below, or a done task resumed (its binding comes before the palette's keys).
                use ottospace_core::commands::View::{Files, Places};
                let goto = this.model.palette.as_ref().is_some_and(|p| matches!(p.view(), Files | Places));
                if goto {
                    this.dispatch(Action::GoToSplit, this.input, window, cx);
                } else if this.design_key(ottospace_core::model::design::DesignAct::Keep, window, cx) {
                } else if this.model.bug.is_some() {
                    this.bug_send(false, window, cx);
                } else if this.model.talk_sends() && this.model.talk_typing() {
                    this.dispatch(Action::TalkSendNow, this.input, window, cx);
                } else if ottospace_mac::window::key_repeating() {
                    // Held, it opened the box or sent the one: never what comes after.
                } else if this.pair_confirm_key(window, cx) {
                } else if this.model.compose_keys() {
                    this.dispatch(Action::ComposeSubmit { open: true }, this.input, window, cx);
                } else if let Some(pane) = this.model.program_done_takes() {
                    let wait = ottospace_core::model::program_edit::Step::Done { pane };
                    this.dispatch(Action::ProgramEdit { wait }, this.input, window, cx);
                } else if this.comments_go(this.input, window, cx) {
                } else if let Some(start) = this.model.start_key() {
                    this.dispatch(start, this.input, window, cx);
                } else if let Some(Action::TaskDone { id }) = this.model.done_key() {
                    this.done(id, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &agent_mode::AgentMenuKey, window, cx| this.agent_open(None, true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &agent_mode::AgentOff, window, cx| {
                this.agent_level(ottospace_core::agent_mode::Level::Off, window, cx)
            }))
            .on_action(cx.listener(|this, _: &agent_mode::AgentSee, window, cx| {
                this.agent_level(ottospace_core::agent_mode::Level::See, window, cx)
            }))
            .on_action(cx.listener(|this, _: &agent_mode::AgentAct, window, cx| {
                this.agent_level(ottospace_core::agent_mode::Level::Act, window, cx)
            }))
            .on_action(cx.listener(|this, _: &listen::Transcribe, window, cx| this.transcribe_key(window, cx)))
            .on_action(cx.listener(|this, _: &listen::PauseTranscribing, window, cx| this.pause_key(window, cx)))
            // With no bug button its key is no key of ottospace's: it goes on as unbound.
            .on_action(cx.listener(|this, _: &ReportBug, window, cx| match this.model.bug_icon() {
                true => {
                    this.error = this.bug_start(this.input, window, cx).err();
                    cx.notify();
                }
                false => cx.propagate(),
            }))
            .on_action(cx.listener(|this, _: &comment::CommentAnywhere, window, cx| {
                this.error = this.comment_start(this.input, false, window, cx).err();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CapturePane, window, cx| {
                this.error = this.capture_pane(None, this.input, window, cx).err();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &AddToRepos, window, cx| this.add_focused_folder(window, cx)))
            .on_action(cx.listener(|this, _: &DeleteDoneWorktrees, window, cx| {
                drop(this.dispatch(Action::WorktreesDelete, this.input, window, cx))
            }))
            .on_action(cx.listener(|this, _: &StartFresh, window, cx| {
                drop(this.dispatch(Action::StartFresh, this.input, window, cx))
            }))
            .on_action(cx.listener(|this, _: &NextTask, window, cx| this.next_task(window, cx)))
            // ⌘⇧N: the quick note box, its pills what is there now; its folder's word made here.
            .on_action(cx.listener(|this, _: &QuickNote, window, cx| {
                let Some(word) = collect::new_word() else { return };
                this.dispatch(Action::Tick { now: now_ms() }, this.input, window, cx);
                let transcript = this.listen_path().map(|path| path.to_string_lossy().into_owned());
                let open = Action::QuickOpen { now: now_ms(), word, transcript };
                drop(this.dispatch(open, this.input, window, cx))
            }))
            // ⌘I, ⌘⇧I, ⌘⌃I: a page for an idea.
            .on_action(cx.listener(|this, _: &NewIdea, window, cx| this.new_idea(Axis::Right, None, window, cx)))
            .on_action(cx.listener(|this, _: &NewIdeaBelow, window, cx| this.new_idea(Axis::Down, None, window, cx)))
            .on_action(cx.listener(|this, _: &NewIdeaWorkspace, window, cx| {
                this.new_idea(Axis::Right, Some(host_window::new_uid()), window, cx)
            }))
            // Tasks ▸ New Project and the palette.
            .on_action(cx.listener(|this, _: &NewProject, window, cx| {
                this.row_menu_act(Action::ProjectAdd { add: ottospace_core::projects::Add::Project }, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewTodo, window, cx| {
                this.row_menu_act(Action::ProjectAdd { add: ottospace_core::projects::Add::Todo }, window, cx)
            }))
            // Tasks ▸ This Week's Focus… and the palette: its editor.
            .on_action(cx.listener(|this, _: &crate::week_focus::WeekFocus, window, cx| {
                drop(this.dispatch(Action::FocusEditOpen, this.input, window, cx))
            }))
            .on_action(cx.listener(|this, _: &SplitRight, window, cx| {
                this.dispatch(Action::Split { axis: Axis::Right, kind: Kind::Terminal }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitDown, window, cx| {
                this.dispatch(Action::Split { axis: Axis::Down, kind: Kind::Terminal }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PickPane, window, cx| this.toggle_picker(Axis::Right, window, cx)))
            .on_action(cx.listener(|this, _: &PickPaneDown, window, cx| this.toggle_picker(Axis::Down, window, cx)))
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| {
                this.dispatch(Action::FocusCycle { delta: 1 }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPrev, window, cx| {
                this.dispatch(Action::FocusCycle { delta: -1 }, this.input, window, cx);
            }))
            // As the green button: `zoom_asks` turns it into Fill the Whole Display.
            .on_action(cx.listener(|_, _: &ZoomWindow, window, _| window.zoom_window()))
            .on_action(cx.listener(|this, _: &FillDisplay, window, cx| {
                this.dispatch(Action::FillDisplay, this.input, window, cx);
            }))
            // A box that is open has the key: the new-task box files for later (`compose_key`), but not
            // while the editor has its line.
            .on_action(cx.listener(|this, _: &Zen, window, cx| {
                let boxed = this.model.compose_keys() && !this.model.editor_keys();
                if boxed || this.model.bug.is_some() {
                    return cx.propagate();
                }
                // Held down, it neither flickers nor starts zen once the box closed.
                if !ottospace_mac::window::key_repeating() {
                    this.dispatch(Action::Zen, this.input, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                this.ask_quit(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowKeys, window, cx| {
                this.dispatch(Action::ToggleKeys, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &AxOverlay, window, cx| {
                if let Err(err) = this.toggle_ax_overlay(false, window, cx) {
                    this.error = Some(err);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                this.dispatch(Action::PaneTabNew, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveTabToTask, window, cx| {
                this.dispatch(Action::PaletteTasks, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoBack, window, cx| this.go_history(-1, window, cx)))
            .on_action(cx.listener(|this, _: &GoForward, window, cx| this.go_history(1, window, cx)))
            .on_action(cx.listener(|this, _: &NextChat, window, cx| {
                this.dispatch(Action::TalkCycle { delta: 1 }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PrevChat, window, cx| {
                this.dispatch(Action::TalkCycle { delta: -1 }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &HideSpace, window, cx| {
                this.hide_space(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoHome, window, cx| {
                this.dispatch(Action::SpaceOpen { space: Owner::Home }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                this.dispatch(Action::PaneTabStep { delta: 1 }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| {
                this.dispatch(Action::PaneTabStep { delta: -1 }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.ask_close_tab(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::NewWebPage, window, cx| {
                this.dispatch(Action::WebNew { axis: Axis::Right }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::NewWebPageBelow, window, cx| {
                this.dispatch(Action::WebNew { axis: Axis::Down }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::WebTools, window, cx| {
                this.dispatch(Action::WebTools { axis: Axis::Right }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::WebToolsBelow, window, cx| {
                this.dispatch(Action::WebTools { axis: Axis::Down }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::FileExplorer, window, cx| {
                this.dispatch(Action::ExplorerOpen { root: None, axis: Axis::Right }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::CodeCity, window, cx| {
                this.dispatch(Action::CityPane { axis: Axis::Right }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::FileExplorerBelow, window, cx| {
                this.dispatch(Action::ExplorerOpen { root: None, axis: Axis::Down }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::ReviewChanges, window, cx| {
                this.review_opens(window, cx);
                this.dispatch(Action::ReviewOpen { root: None }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::ShowChanges, window, cx| {
                // Where the code view is on, it lists them.
                if !this.model.sections().contains(&Section::Changes) {
                    return this.show_code(window, cx);
                }
                this.dispatch(Action::ToggleSection { section: Section::Changes }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::ShowCode, window, cx| {
                this.show_code(window, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::commands::MovePane, window, cx| this.stage_press(window, cx)))
            .on_action(cx.listener(|this, _: &crate::commands::RenameTab, window, cx| {
                this.dispatch(Action::TabEdit { tab: None }, this.input, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &zoom::CanvasNearer, window, cx| {
                    this.canvas_key(zoom::key_step(true), window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &zoom::CanvasFarther, window, cx| {
                this.canvas_key(zoom::key_step(false), window, cx)
            }))
            .on_action(cx.listener(|this, _: &zoom::CanvasFit, window, cx| {
                this.canvas_key(ottospace_core::model::canvas::CanvasStep::Fit, window, cx)
            }))
            .on_action(cx.listener(|this, _: &zoom::ZoomToggle, window, cx| {
                this.dispatch(Action::ZoomOut, this.input, window, cx);
            }))
            // ⌘W: the focused pane closes.
            .on_action(cx.listener(|this, _: &ClosePane, window, cx| {
                this.dispatch(Action::Close { pane: None }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusLeft, window, cx| {
                this.dispatch(Action::FocusDir { dir: Dir::Left }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusRight, window, cx| {
                // On the left rail's …: its menu, as → in list mode.
                if this.model.rail_focus == Some(RailFocus::More) && this.input == Origin::User {
                    return this.open_rail_more(window, cx);
                }
                this.dispatch(Action::FocusDir { dir: Dir::Right }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusUp, window, cx| {
                this.dispatch(Action::FocusDir { dir: Dir::Up }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusDown, window, cx| {
                this.dispatch(Action::FocusDir { dir: Dir::Down }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ResizeLeft, window, cx| {
                this.dispatch(Action::Resize { dir: Dir::Left }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ResizeRight, window, cx| {
                this.dispatch(Action::Resize { dir: Dir::Right }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ResizeUp, window, cx| {
                this.dispatch(Action::Resize { dir: Dir::Up }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ResizeDown, window, cx| {
                this.dispatch(Action::Resize { dir: Dir::Down }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwapLeft, window, cx| {
                this.dispatch(Action::SwapDir { dir: Dir::Left }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwapRight, window, cx| {
                this.dispatch(Action::SwapDir { dir: Dir::Right }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwapUp, window, cx| {
                this.dispatch(Action::SwapDir { dir: Dir::Up }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwapDown, window, cx| {
                this.dispatch(Action::SwapDir { dir: Dir::Down }, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Equalize, window, cx| {
                this.dispatch(Action::Equalize, this.input, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FitPane, window, cx| {
                this.dispatch(Action::Fit { pane: None }, this.input, window, cx);
            }))
    }
}

impl Workspace {
    /// The web panes' pages as this frame shows them, in whichever window (`stage`). `active`: one of the windows
    /// that draw panes has the keyboard.
    pub(crate) fn web_pages_sync(&mut self, active: bool) {
        // A web pane closed: its page closes too; one not on show is hidden, unless a task records or
        // uses it (it paints on, off screen); the one with the keyboard, in the window that has it, is focused.
        let keyboard = self.model.keyboard_web().filter(|_| active);
        let shown = self.model.seen_panes();
        let webs = self.model.panes.iter().filter_map(|p| match &p.kind {
            Kind::Web { url, profile } => {
                let unseen = self.model.agent.opened.contains_key(&p.id);
                // Recorded, as if on show; one a task uses only stays live: it opens none the user has not seen.
                Some((p.id, url.as_str(), profile.as_deref(), unseen, self.web_seen(p.id), keyboard == Some(p.id)))
            }
            _ => None,
        });
        let tools = self.model.panes.iter().filter_map(|p| match p.kind {
            Kind::WebTools { of } => Some((p.id, of, shown.contains(&p.id), keyboard == Some(p.id))),
            _ => None,
        });
        let pages: Vec<(PaneId, ottospace_core::model::web::Page)> = (self.model.panes.iter())
            .filter_map(|p| match &p.kind {
                Kind::Page { page } => Some((p.id, page.clone())),
                _ => None,
            })
            .collect();
        let local = pages
            .iter()
            .map(|(id, page)| (*id, self.page_path(page), shown.contains(id), keyboard == Some(*id), page.clone()));
        let local = local.collect();
        let desks = self.model.desktop_panes().filter_map(|(id, host)| match self.workers.desks.shown(host)? {
            workers::desktop::Shown::Up(url) => Some((id, url, shown.contains(&id))),
            workers::desktop::Shown::Opening(_) => None,
        });
        self.web.sync(webs.collect(), tools.collect(), local, desks.collect());
        for pane in self.model.panes.iter().filter(|p| matches!(p.kind, Kind::Web { .. })) {
            let opened = self.model.agent.opened.contains_key(&pane.id);
            self.web.guard(pane.id, (self.model.web_guard(pane.id), opened));
        }
        // A held page's responses checked where they came from; its requests kept for `web_network`.
        let webs = self.model.panes.iter().filter(|p| matches!(p.kind, Kind::Web { .. }));
        let webs = webs.map(|p| web::Recorded {
            pane: p.id,
            on: self.model.web_guard(p.id).is_some(),
            record: self.model.web_records(p.id),
            bodies: self.model.web_bodies(p.id),
        });
        self.web.records(webs.collect());
    }

    /// The conversations' pages as this frame shows them: a moved pane's window draws them too (`stage`).
    pub(crate) fn chat_pages_sync(&mut self) {
        // The conversation's page, made warm with the flag, painting only while on show; told what a
        // change outside an action did (a clock, a picture read).
        let chat_shown = self.chat_page_subject().is_some();
        // Not while it slides closed, its cover still drawn.
        if !chat_shown && self.slides.ghost != Some(overlays::Kept::Talk) {
            self.drawer.page.borrow_mut().uncovered();
        }
        // The warm page's size until laid out: its host's, the drawer's body (`docs/ai/web-conversation.md`).
        let body = self.drawer.body.get().size;
        let body = (f32::from(body.width) as i32, f32::from(body.height) as i32);
        let size = Some(body).filter(|(w, h)| *w > 0 && *h > 0);
        let open = self.chat_page_on() && !chat_page::page_held();
        self.web.chat_sync(web::ChatHost::Talk, open, chat_shown, size);
        // The other conversation panes on show: a page each.
        self.chat_kept_sync();
        self.chat_page_sync();
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = Instant::now();
        // As it is drawn, not as it changed: a stall between the two is no time in front of the user.
        self.keys_seen(window.is_window_active() || self.stage_or_main_keys());
        self.sidebar_build.set((None, 0));
        self.renders += 1;
        self.city_glide_waits();
        chat_trace::mark("render", || {
            let f = window.frame_facts().unwrap_or_default();
            let age = |at: Instant| start.saturating_duration_since(at).as_micros() as u64;
            let page = self.model.compose.as_ref().and_then(|_| self.web.chat_painted(web::ChatHost::Compose));
            serde_json::json!({
                "output": self.output, "compose_age_us": page.map(age),
                "tick_age_us": f.stepped.map(age), "no_drawable": f.no_drawable,
                "n": self.renders, "forced": self.injected, "steps": f.steps,
                "handed": f.handed, "shown": f.shown, "dropped": f.dropped, "wait_us": f.drawable_wait_us,
            })
        });
        let trace_us = start.elapsed().as_micros() as u64;
        terminal::frame_begun();
        let web_start = Instant::now();
        self.web_pages_sync(window.is_window_active() || self.side_rail.ours_has);
        let chat_start = Instant::now();
        self.chat_pages_sync();
        // The new-task box's page (`chat_page::task_box`).
        let compose_start = Instant::now();
        self.box_page_sync(cx);
        self.city_card_sync();
        self.pages_await();
        let compose_us = compose_start.elapsed().as_micros() as u64;
        // The cell on this display's pixel grid: again once the window moves to another scale.
        self.cell = terminal::cell_size(window);
        self.scale = window.scale_factor();
        // Each state drawn: the program whose terminal got or lost the focus hears it.
        self.tell_focus(cx);
        // A frame: the tick runs each frame for a while, to take what follows it.
        ottospace_mac::wake::post();
        // Every task's letters for each badge drawn (`task_badge`): again only when they can change.
        let badges_of = Some(self.model.badges_of());
        if badges_of != self.badges_of {
            self.badges_of = badges_of;
            *self.badges.borrow_mut() = self.model.badges();
        }
        // This frame draws every action so far: the replies held for it can go (`settle`).
        self.drawn_seq = self.seq;
        self.output = false;
        self.rendered_at = Some(Instant::now());
        self.city_spin_frames(window, cx);
        // `cut_texts` lists this frame's texts only.
        CUT_TEXTS.with_borrow_mut(Vec::clear);
        for pane in &self.model.panes {
            self.cells.entry(pane.id).or_default();
            self.frames.entry(pane.id).or_default();
        }
        // Where the robots, headers and pages were is last frame's: read before it is cleared.
        self.render_ghosts(window, cx);
        let over_windows = self.render_ghost_windows(window);
        self.controls.begin(window);
        self.chip_line.set(None);
        // Before anything is drawn this frame: where the drawer and the rail were is last frame's.
        let seal = self.render_seal(window);
        let fly = self.render_fly(window, cx);
        self.bars.begin();
        self.move_toast(window);
        // The Repos list, the tabs and spaces, and ⌘/'s Known are noted again only while drawn.
        let drawn_anew = |mark: &Mark| {
            matches!(
                mark,
                Mark::Repo(_)
                    | Mark::Checkout(_)
                    | Mark::Routine(_)
                    | Mark::Factory(_)
                    | Mark::Applet(_)
                    | Mark::Change(_)
                    | Mark::Own(_)
                    | Mark::Project(_)
                    | Mark::Past(_)
                    | Mark::HistoryUsage
                    | Mark::BarHeader
                    | Mark::SectionDot(_)
                    | Mark::Tab(_)
                    | Mark::ToastCard(_)
                    | Mark::ToastClose(_)
                    | Mark::ToastOffer(_)
                    | Mark::ToastNewTask(_)
                    | Mark::ToastDispatch(_)
                    | Mark::Space(_)
                    | Mark::KeysKnown
                    | Mark::StatusMode
                    | Mark::StatusResting
                    | Mark::StatusPlace
                    | Mark::StatusLanguage
                    | Mark::StatusMeeting
                    | Mark::StatusAgents
                    | Mark::StatusUsage
                    | Mark::StatusItem(_)
                    | Mark::StatusLimits
                    | Mark::Overlay(_)
                    | Mark::OfferWords(_)
                    | Mark::OfferTip
                    | Mark::CentredBox
                    | Mark::OfferThumb(_)
                    | Mark::DictateRing
                    | Mark::DictateStrip
                    | Mark::StatusDictation
                    | Mark::DictateCard
                    | Mark::CommentTray(_)
                    | Mark::ThreadFoot(_)
                    | Mark::ThreadTyped
                    | Mark::ThreadChip(_)
                    | Mark::Conflict(..)
                    | Mark::ProgramEdit(..)
                    | Mark::ViewerPlus(_)
                    | Mark::AgentRow(_)
            )
        };
        self.marks.borrow_mut().retain(|mark, _| !drawn_anew(mark));
        // The pane drag is over, however it ended (a drop, Esc, a release outside the window):
        // no drop zone may stay drawn.
        if !cx.has_active_drag() {
            self.drop_at = None;
        }
        // The modifiers down now light their caps in the list of an empty tab or pane.
        let held = keycaps::held(window);
        self.caps_drawn.set(held);
        self.home.borrow_mut().keep_floors(|floor| match floor {
            home::Floor::Main => true,
            home::Floor::Rail | home::Floor::Curtain => false,
            // An empty pane's alone: one filled since (a city pane) keeps no hints' bounds.
            home::Floor::Pane(id) => self.model.pane(id).is_some_and(|p| p.kind == Kind::Empty),
        });
        // Zoomed out at rest the tiles cover the panes area: the tab under them is not drawn.
        let (zoom, covered) = self.render_zoom(window, cx);
        // Zen draws its one pane, or the editor on a message, in the tab's place.
        let zen = self.render_editor_zen(cx).or_else(|| self.render_zen(cx));
        let zoned = zen.is_none();
        let covered = covered || !zoned;
        // The code view, in the panes' place too (`code_flip`).
        let code = self.render_code_here(window, cx);
        let covered = covered || code.is_some();
        // The tab on show: the live tree.
        let panes = Instant::now();
        let slide = self.pane_edge(covered, window);
        let tree = self.model.layout.as_ref().filter(|_| !covered).map(|root| self.render_node(root, cx));
        let tree = self.stage_line(tree, cx);
        let panes_us = panes.elapsed().as_micros() as u64;
        self.all_clear_step(window);
        // Its city behind its panes (`city_behind`), under the tree.
        let behind = tree.as_ref().and_then(|_| self.render_city_behind(cx));
        // Only while the tab on show has no panes. Its lines are built once and kept: a frame
        // that moves nothing (a terminal printing in another tab) only paints them again.
        let keep_out = self.home.borrow().keep_out();
        // Home's screen, or an empty tab of a task, a session or a workbook: the floor and what goes in it.
        let home = (tree.is_none() && !covered).then(|| self.render_home(self.model.home(&keep_out), held, cx));
        // The left column's width, and the drawer's: as dragged, or half the window when widened.
        // The sidebar and the drawer are overlays: the panes lie as with both collapsed.
        let left = RAIL;
        let half = f32::from(window.viewport_size().width) / 2.;
        // A width dragged in a wider window leaves the panes and its edge in reach in this one.
        let widest = ((f32::from(window.viewport_size().width) - RAIL) / 2.).max(ottospace_core::sidebar::MIN_WIDTH);
        self.slides.sidebar = self.model.sidebar_width.min(widest);
        let drawer = self.model.talk_width.min(half.max(MIN_DRAWER));
        // The editor gets its columns: a narrower drawer widens while it shows, up to half the window.
        let columns =
            ottospace_core::model::editor::COLUMNS as f32 * f32::from(self.cell.width) + 10. + self.drawer_rail_width();
        let drawer = if self.model.editor_shown() { drawer.max(columns.min(half.max(MIN_DRAWER))) } else { drawer };
        // The btw column widens it, the conversation kept as wide, to three quarters of the window at most.
        let most = f32::from(window.viewport_size().width) * 0.75;
        let drawer = if self.btw_drawn() { (drawer + btw::WIDTH).min(most).max(drawer) } else { drawer };
        // Pulled out: over the panes, an edge of them left showing (right of an open sidebar's
        // overlay); eased there and back, at once when the drawer is in the layout.
        let normal = drawer;
        let pulled = self.model.talk_pulled();
        let window_width = f32::from(window.viewport_size().width);
        let window_size = (window_width, f32::from(window.viewport_size().height));
        let shown_left = left + if self.model.sidebar().is_some() { self.slides.sidebar } else { 0. };
        let to = if pulled {
            ottospace_core::model::overlay::pulled_width(window_width, shown_left, drawer)
        } else {
            drawer
        };
        let drawer = self.slides.drawer_width(to, pulled, window);
        self.drawer.width = drawer;
        // The drawer's place and its rail, always: the rail alone while it is collapsed, or an overlay.
        let last = self.slides.kept.take();
        let right_start = Instant::now();
        let (right, right_width, drawer_over) = self.render_right(drawer, cx);
        let drawer_us = right_start.elapsed().as_micros() as u64;
        let inner = (drawer - self.drawer_rail_width()).max(0.);
        let (bar_over, drawer_over, left_in, right_in) = self.overlays_drawn(drawer_over, last, inner, window, cx);
        // The toast keeps clear of an overlay drawer or bar, as far in as it is; over a pulled-out
        // one, as clear as of the drawer at its own width.
        let toast_inner = (drawer.min(normal) - self.drawer_rail_width()).max(0.);
        let toast_right = right_width + if drawer_over.is_some() { toast_inner * right_in } else { 0. };
        let toast_left = match self.docked() {
            Some(width) => width,
            None if bar_over.is_some() => self.slides.sidebar * left_in,
            None => 0.,
        };
        // Pinned and open: the bar or the transcript beside the panes, which make room for it.
        let docked = self.docked().zip(self.model.on_left).and_then(|(width, on)| self.left_body(on, width, cx));
        // Its bounds as the sidebar's (`Mark::Overlay`): a click there is on the rails.
        let docked = docked
            .map(|bar| div().h_full().flex_none().flex().child(bar).child(mark(&self.marks, Mark::Overlay(true))));
        // The top row's room for its spaces: over the centre and the drawer, less the lights, the +,
        // the buttons and the agent chip.
        let centre = f32::from(window.viewport_size().width) - left;
        // The chip whole only while the selected space keeps its room; else its badge alone.
        let whole = self.chip_reserve(window);
        // The comment button and its gap: 32.
        let free = centre - (TRAFFIC_LIGHTS - left).max(0.) - 140. - 32. - go_back::BACK_ROOM;
        let free = free - self.code_button_room(free);
        let reserve = if whole <= free - TITLED_SPACE { whole } else { self.chip_badge().min(whole) };
        let room = free - reserve;
        // The city's live layers under this window (`city_live_layer`): the background is painted
        // round them, so they show through; while opaque, as one fill.
        let around = self.city_background(window);
        let frame = Rc::new(typing_log::Frame {
            sidebar: self.sidebar_build.get().0,
            start,
            built: Cell::new(start),
            prepaint: Cell::new(start),
            paint: Cell::new(start),
            trace_us,
            web_us: chat_start.duration_since(web_start).as_micros() as u64,
            chat_us: compose_start.duration_since(chat_start).as_micros() as u64,
            compose_us,
            panes_us,
            drawer_us,
            sidebar_us: self.sidebar_build.get().1,
        });
        let first = frame.clone();
        let phases = canvas(
            move |_, _, _| {
                first.prepaint.set(Instant::now());
                first
            },
            |_, frame, _, _| frame.paint.set(Instant::now()),
        )
        .absolute()
        .size_0();
        let root = div()
            .size_full()
            // Drawn again under the comment panels, this window would put its own cursor over their cross.
            .children(self.model.comment.is_some().then(|| {
                let cross = |_, _, w: &mut Window, _: &mut App| w.set_window_cursor_style(CursorStyle::Crosshair);
                canvas(|_, _, _| {}, cross).absolute().size_0()
            }))
            .flex()
            .flex_col()
            .when(around.is_none(), |root| root.bg(rgb(theme::BACKGROUND)))
            .child(phases)
            .children(around)
            .text_color(rgb(theme::TEXT))
            .track_focus(&self.focus)
            .capture_any_mouse_down(cx.listener(Self::overlay_press))
            .map(|root| self.input_handlers(root, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .children(zen)
                    .when(zoned, |d| {
                        d
                            // Left: the traffic lights' strip over the rail and the section list. While an
                            // app has the keyboard, ottospace's own chrome fades.
                            .child(
                                div()
                                    .h_full()
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .when(self.model.live.is_some(), |d| d.opacity(0.5))
                                    .child(self.render_lights(cx))
                                    .child(div().flex_1().min_h_0().flex().child(self.render_rail(cx))),
                            )
                            // The top row of spaces from the section list over the drawer; under it the
                            // selected space's tabs over the workspace, and the drawer beside them.
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .child(self.render_spaces(left, room, (reserve, whole), cx))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            .flex()
                                            .children(docked)
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h_full()
                                                    .flex()
                                                    .flex_col()
                                                    .children(self.render_space_tabs(cx))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            // Let the canvas shrink below its content, so a wide
                                                            // image cannot push it past the window; it scales down.
                                                            .min_w_0()
                                                            .min_h_0()
                                                            .w_full()
                                                            .flex()
                                                            .relative()
                                                            .overflow_hidden()
                                                            .children(home)
                                                            .children(code)
                                                            .children(behind)
                                                            .children(tree)
                                                            .children(slide)
                                                            .child(self.zoom_area())
                                                            .children(zoom),
                                                    ),
                                            )
                                            // The drawer (the draft being collected, a conversation, or a brief).
                                            .child(right),
                                    ),
                            )
                            // The side zones sit above the workspace: each casts a soft shadow onto it.
                            // Drawn last, so it lies over the panes. A live app's window is above it all.
                            .child(zone_shadow(left + self.docked().unwrap_or(0.), true))
                            .child(zone_shadow(right_width, false))
                            // The overlays, over the panes and their shadows.
                            .children(bar_over)
                            .children(drawer_over)
                    })
                    // The centred new-task box over the dimmed panes, or its ghost leaving.
                    .children(fly)
                    // Highest, the title strip: its shadow falls on all three zones.
                    .child(title_shadow()),
            )
            // The meeting timeline, directly above the status bar.
            .children(zoned.then(|| self.render_timeline(cx)).flatten())
            .children(zoned.then(|| self.render_status(window, cx)))
            // Only over a parked, drawn pane: a live window sits above ottospace and would cover it.
            .children(
                self.ax_overlay
                    .as_ref()
                    .filter(|o| self.model.ax_overlay && self.model.live != Some(o.pane))
                    .filter(|o| self.model.drawn_panes().contains(&o.pane))
                    .map(ax_debug::Overlay::render),
            )
            .children(self.render_inspector_outline())
            // The toast, over the panes at the bottom right, clear of the overlays: it takes no room.
            // A live app's window is above it.
            .children(self.render_toast(toast_right, centre - toast_right - toast_left, cx))
            // Ask's card, in a test run (outside one, its panel).
            .children(self.render_ask(cx))
            .children(over_windows)
            // The side rail, in a test run (outside one, its panel).
            .children(self.render_side_rail(window, cx))
            // Over everything of ottospace's own. It is never on while an app's window is.
            .children((!self.stage_menu_away()).then(|| self.render_row_menu(window, cx)).flatten())
            .children((!self.stage_robot_away()).then(|| self.render_agent_menu(window, cx)).flatten())
            .children(self.render_applet_about(cx))
            .children(self.render_slot_dialog(cx))
            .children(self.render_pairing_dialog(cx))
            .children(self.render_week_focus(cx))
            .children(self.model.sneak.as_ref().map(|sneak| sneak::labels(sneak, None)))
            .children(self.model.picker.as_ref().map(|picker| self.render_picker(picker, cx)))
            .children(self.model.palette.as_ref().map(|palette| self.render_palette(palette, cx)))
            .children(self.model.clone.as_ref().map(|dialog| self.render_clone(dialog, cx)))
            .children(self.model.cookie_import.as_ref().map(|dialog| self.render_cookie_import(dialog, cx)))
            .children(self.model.profile_rules.as_ref().map(|dialog| self.render_profile_rules(dialog, cx)))
            .children(self.model.speech_compare.as_ref().map(|compare| self.render_speech_compare(compare, cx)))
            .children(self.render_pointing())
            .when(self.model.keys, |d| d.child(self.render_keys(cx)))
            .children(self.render_quick_look(window, cx))
            // Over the window's own controls: the bug report's frozen picture.
            .children(self.render_bug(window, cx))
            .children(self.model.confirm.as_ref().map(|confirm| self.render_confirm(confirm, cx)))
            // Over everything: nothing under it takes a click.
            .children(self.model.curtain.as_ref().map(|curtain| self.render_curtain(curtain, window_size, cx)))
            .children(self.render_curtain_lift(window_size, cx))
            .children(self.gallery.map(ui::gallery::view))
            .children(seal)
            .child(self.hold_bar(cx))
            .child(frame_probe(frame.clone(), self.typing_log.clone(), self.renders, self.seq));
        frame.built.set(Instant::now());
        root
    }
}

/// Painted last: notes in the trace that frame `number` is drawn, and how long it took from
/// `render` (layout, prepaint and paint).
fn frame_probe(
    frame: Rc<typing_log::Frame>,
    typing: Rc<RefCell<typing_log::Log>>,
    number: u64,
    seq: u64,
) -> impl IntoElement {
    let paint = move |_, _, _: &mut Window, _: &mut App| {
        let now = Instant::now();
        let stages = frame.stages(now);
        let us = now.duration_since(frame.start).as_micros() as u64;
        typing.borrow_mut().paint(now, us, stages, frame.sidebar);
        chat_trace::mark("frame_paint", || serde_json::json!({ "n": number, "stages_us": stages }));
        let took = us as f64 / 1000.0;
        trace::record("frame", serde_json::json!({ "number": number, "seq": seq, "took_ms": took }));
    };
    canvas(|_, _, _| {}, paint).absolute().size_0()
}

/// `ottospace ctl '<json request>'`: sends one request to the running app, prints the reply.
fn ctl(args: &[String]) -> ! {
    let Some(request) = args.first() else {
        eprintln!("usage: ottospace ctl '{{\"cmd\":\"state\"}}'");
        std::process::exit(2);
    };
    // An agent ottospace started for a task carries its pass: the reply knows whose it is.
    let request = control::with_pass(request, pass::from_env().as_deref());
    let reply = control::send(&control::path(), &request).unwrap_or_else(|err| {
        eprintln!("no Taloplex at {}: {err}", control::path().display());
        std::process::exit(1);
    });
    println!("{reply}");
    // Exit 0 only when the app accepted the request, so scripts can test the result.
    let ok = serde_json::from_str::<serde_json::Value>(&reply).is_ok_and(|v| v["ok"] == true);
    std::process::exit(if ok { 0 } else { 1 });
}

/// `session_search`'s reply: the repository of `dir`'s sessions searched, but those in the folders
/// `apart`; its excerpts untrusted.
fn session_search(
    dir: &str,
    dirs: &ottospace_sessions::ConfigDirs,
    query: &str,
    limit: Option<usize>,
    skip: &[(ottospace_core::runner::RunnerId, String)],
    apart: &[String],
) -> String {
    use ottospace_sessions::search;
    let readers = ottospace_sessions::readers(dirs);
    let readers: Vec<_> = readers.iter().map(|reader| reader.as_ref()).collect();
    let home = PathBuf::from(config::user_home());
    let real = |dir: &Path| dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let apart: Vec<PathBuf> = apart.iter().map(|dir| real(Path::new(dir))).collect();
    let found = search::dirs_of(Path::new(dir), Some(&home)).and_then(|mut checkouts| {
        checkouts.retain(|dir| !apart.contains(&real(dir)));
        search::search(&readers, &checkouts, query, limit.unwrap_or(search::DEFAULT_HITS), skip)
    });
    let found = match found {
        Ok(found) => found,
        Err(err) => return control::error(&format!("session_search: {err}")),
    };
    let hits: Vec<serde_json::Value> = (found.hits.iter())
        .map(|hit| {
            serde_json::json!({
                "runner": hit.runner.name(), "session": hit.session, "cwd": hit.cwd, "title": hit.title,
                "started": hit.started, "at": hit.at, "from": hit.from, "excerpt": hit.excerpt, "score": hit.score,
            })
        })
        .collect();
    serde_json::json!({
        "ok": true,
        "untrusted": true,
        "warning": search::WARNING,
        "hits": hits,
        "sessions": found.sessions,
        "searched": found.searched,
        "cut": found.cut,
    })
    .to_string()
}

/// `runner`'s session `id`, in any folder: its title, if it has one. `None`: no such session.
fn session_titled(config: &ottospace_sessions::ConfigDirs, runner: &str, id: &str) -> Option<Option<String>> {
    let reader =
        ottospace_core::runner::RunnerId::named(runner).and_then(|id| ottospace_sessions::reader(id, config))?;
    reader.titled(id)
}

/// `ottospace sessions [dir]`: the agent sessions of the directory's repository, worktrees included,
/// as JSON. Names, counts and times only; see `docs/ai/sessions.md`.
fn sessions(dir: Option<&String>) -> ! {
    use ottospace_sessions::{config_dirs, git::checkouts, readers, report::report};
    const USAGE: &str = "usage: ottospace sessions [dir]\n\
        Prints the Claude Code and Codex sessions of the repository at <dir> (an absolute path;\n\
        default: the current directory) as JSON: names, counts and times only.";
    if dir.is_some_and(|d| d == "--help" || d == "-h") {
        println!("{USAGE}");
        std::process::exit(0);
    }
    // No directory, an empty or relative one, or one that is not there: an error, never "all sessions".
    let dir = dir.map(PathBuf::from).map_or_else(std::env::current_dir, Ok);
    let readers = readers(&config_dirs());
    let readers: Vec<_> = readers.iter().map(|reader| reader.as_ref()).collect();
    let report = dir.and_then(|dir| checkouts(&dir)).and_then(|dirs| report(&readers, &dirs, now_ms(), 5));
    match report {
        Ok(report) => println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default()),
        Err(err) => {
            eprintln!("agents: {err}\n{USAGE}");
            std::process::exit(2);
        }
    }
    std::process::exit(0);
}

/// The `--version` line. `scripts/package.sh` passes the commit and its date in at compile time;
/// a plain `cargo build` has neither.
fn version_line(version: &str, commit: Option<&str>, date: Option<&str>) -> String {
    format!("ottospace {version} ({})", build_of(commit, date))
}

/// The build in the `--version` line and the About panel: `a4a2582c0ffe, 2026-11-12T08:09:00Z`.
fn build_of(commit: Option<&str>, date: Option<&str>) -> String {
    match (commit.filter(|c| !c.is_empty()), date.filter(|d| !d.is_empty())) {
        (Some(commit), Some(date)) => format!("{commit}, {date}"),
        (Some(commit), None) => commit.to_string(),
        _ => "local build".to_string(),
    }
}

/// The build, short, for the state: `0.1.0 · a4a2582` (seven characters of the commit), or
/// `0.1.0 · local` for a plain `cargo build`.
fn version_tag(version: &str, commit: Option<&str>) -> String {
    match commit.filter(|c| !c.is_empty()) {
        Some(commit) => format!("{version} · {}", commit.chars().take(7).collect::<String>()),
        None => format!("{version} · local"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "ctl") {
        ctl(&args[2..]);
    }
    // `$EDITOR` of a program in a terminal: waits for the user.
    if args.get(1).is_some_and(|a| a == "edit") {
        program_edit::main(&args[2..]);
    }
    // The MCP server of a task's agent: a client of the socket, as `ctl`, its pass kept.
    if args.get(1).is_some_and(|a| a == "mcp") {
        mcp::main();
    }
    // `ottospace remote`: the remote devices' token and URLs.
    if args.get(1).is_some_and(|a| a == "remote") {
        std::process::exit(remote::print_info());
    }
    // Started from a task agent's shell (a dev build): that pass is its, not for our children.
    // SAFETY: no thread has started yet.
    unsafe { std::env::remove_var(pass::VAR) };
    // The variable that held the pass itself before it moved to a file (an older build's agent).
    // SAFETY: as above.
    unsafe { std::env::remove_var("OTTOSPACE_TASK_PASS") };
    // Hidden while its output has no stable shape. Reads other programs' session files.
    if args.get(1).is_some_and(|a| a == "sessions") {
        sessions(args.get(2));
    }
    // `ottospace skill` prints the agent guide; `--stub` prints the SKILL.md that points to it, `--socket`
    // the control socket's reference.
    if args.get(1).is_some_and(|a| a == "skill") {
        let text = match args.get(2).map(String::as_str) {
            Some("--stub") => SKILL_STUB,
            Some("--socket") => SOCKET_GUIDE,
            _ => SKILL_GUIDE,
        };
        print!("{text}");
        return;
    }
    // `ottospace config check`: what `config.ts` registers, run by hand.
    if args.get(1).is_some_and(|a| a == "config") {
        config_ts::command(&args[2..]);
    }
    // Hidden: the made-up full-screen program a timed run types into (`typing`).
    if args.get(1).is_some_and(|a| a == "typing-echo") {
        typing::echo_main();
    }
    // Hidden: a session's file replayed through the city's live path, to debug a quiet city.
    if args.get(1).is_some_and(|a| a == "city-replay") {
        city_replay::main(&args[2..]);
    }
    // Hidden: Apple's recogniser in a child of its own, one per start (`speech_helper`).
    if args.get(1).is_some_and(|a| a == "speech-helper") {
        speech_helper::main(&args[2..]);
    }
    // Brings back windows stranded off screen; no app need run.
    if args.get(1).is_some_and(|a| a == "rescue") {
        give_back::rescue_command();
    }
    // Hidden: the guardian the app starts, which gives its windows back if it dies.
    if args.get(1).is_some_and(|a| a == "guard") {
        give_back::guard(args.get(2));
    }
    // Which build this is, e.g. "ottospace 0.1.0 (a4a2582c0ffe, 2026-11-12T08:09:00Z)".
    if args.get(1).is_some_and(|a| a == "--version" || a == "-V") {
        let (commit, date) = (option_env!("OTTOSPACE_COMMIT"), option_env!("OTTOSPACE_BUILD_DATE"));
        println!("{}", version_line(env!("CARGO_PKG_VERSION"), commit, date));
        return;
    }
    // Saves what a frozen window did, samples it, and with `--picture` pictures it (`freeze`).
    if args.get(1).is_some_and(|a| a == "freeze") {
        freeze::command(&args[2..]);
    }
    // Anything else is a mistake (`ottospace skills`, `--help`). Starting the app for it would
    // open a second window and restore the running instance's hosted windows.
    if let Some(unknown) = args.get(1) {
        eprintln!(
            "unknown command: {unknown}\nusage: ottospace [ctl '<json request>' | mcp | skill [--stub] | config check [file] | rescue | freeze [--picture] | --version]"
        );
        std::process::exit(2);
    }

    // One ottospace per home: a second launch brings the running one forward and exits. A test
    // run, or a run with its own `OTTOSPACE_HOME`, is not held back.
    if let Err(pid) = running::hold() {
        let shown = pid.and_then(|pid| i32::try_from(pid).ok()).is_some_and(ottospace_mac::ax::activate);
        let pid = pid.map_or(String::new(), |pid| format!(" (pid {pid})"));
        let hint = if shown { "" } else { ", not brought to the front" };
        eprintln!("Taloplex is already running{pid}{hint}; another folder: set OTTOSPACE_HOME");
        std::process::exit(0);
    }
    // Before any thread: one that uses the heap while it loads crashes. Why it failed, if it did: `Pages::start`.
    let _ = web::load();
    // E2E runs get no window hosting, so tests cannot move or strand the user's real windows.
    // The exception is `OTTOSPACE_HOST_ONLY=<pid>`: hosting is on for that one process only (the
    // canary the test started), which lets tests cover real window handling.
    let host_only: Option<i32> = std::env::var("OTTOSPACE_HOST_ONLY").ok().and_then(|pid| pid.parse().ok());
    let hosting = std::env::var_os("OTTOSPACE_E2E").is_none() || host_only.is_some();
    if hosting {
        capture::init();
        // A test must not raise a system permission prompt: fail instead.
        if !ax::is_trusted(host_only.is_none()) {
            eprintln!("grant Accessibility access to your terminal, then rerun");
            std::process::exit(1);
        }
        // Windows a run that ended without its quit left hosted. A test run keeps its record in
        // its own folder (`OTTOSPACE_HOME`), or none, and moves only its canary's.
        give_back::leftovers(host_only);
    }
    // TERM, INT, HUP: a quit, so hosted windows go back.
    give_back::on_signals();
    trace::arm();
    event_log::arm();
    trace::record("start", serde_json::json!({ "pid": std::process::id(), "hosting": hosting }));
    let (version, commit) = (env!("CARGO_PKG_VERSION"), option_env!("OTTOSPACE_COMMIT"));
    let start = serde_json::json!({
        "pid": std::process::id(), "version": version, "commit": commit, "hosting": hosting, "displays": displays()
    });
    event_log::event("start", start);
    let control = control::serve().map_err(|err| eprintln!("control socket off: {err}")).ok();
    // The socket is this run's: so is the folder of its agents' pass files beside it.
    if control.is_some() {
        pass::sweep(&pass::folder());
    }
    // For `osi`: which program the running app is.
    running::write();

    Application::new().with_assets(Assets).run(move |cx: &mut App| {
        // Run as a bare binary (`ottospace`, `cargo run`) there is no bundle to supply the icon.
        ottospace_mac::window::set_dock_icon(include_bytes!("../assets/ottospace.icns"));
        cx.bind_keys(keymap());
        // A change of the displays may leave GPUI drawing on none (`stall`).
        display::watch();
        // A main thread that stops answering, logged with its stacks (`watchdog`).
        watchdog::arm();
        // The menu bar lists the same actions; the app-level ones are handled here.
        cx.on_action(|_: &Hide, cx| cx.hide());
        cx.on_action(|_: &About, cx| {
            let (commit, date) = (option_env!("OTTOSPACE_COMMIT"), option_env!("OTTOSPACE_BUILD_DATE"));
            cx.activate(true);
            ottospace_mac::window::show_about(env!("CARGO_PKG_VERSION"), &build_of(commit, date));
        });
        cx.set_menus(menus::app_menus());
        let (width, height) = e2e_window().unwrap_or((1400., 900.));
        let mut bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        // A test run stays out of the user's way: a background app that never takes the keyboard,
        // with its window at a free corner of the screens, all but a sliver of it off screen.
        // (A sliver, because a window with nothing showing is not drawn, and tests wait on layout.)
        // `OTTOSPACE_E2E_SHOW` keeps the window where it can be looked at.
        let quiet = !hosting;
        if quiet {
            ottospace_mac::window::stay_in_background();
            if std::env::var_os("OTTOSPACE_E2E_SHOW").is_none() {
                let corner = display::parking_spot(f64::INFINITY);
                bounds.origin = point(px(corner.x as f32 - E2E_SLIVER), px(corner.y as f32 - E2E_SLIVER));
            }
        }
        // Draw under the title bar; the top bar leaves room for the traffic lights.
        let titlebar = TitlebarOptions {
            title: Some("Taloplex".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(10.), px(13.))),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(titlebar),
            focus: !quiet,
            ..Default::default()
        };
        let workspace = cx
            .open_window(options, |window, cx| cx.new(|cx| Workspace::new(hosting, host_only, control, window, cx)))
            .expect("open window");
        // Quit comes here from the menu when the window is not the active one (minimised, say):
        // the workspace handles it first otherwise. Either way it may ask.
        cx.on_action(move |_: &Quit, cx| {
            if workspace.update(cx, |this, window, cx| this.ask_quit(window, cx)).is_err() {
                cx.quit();
            }
        });
        // The red close button asks the same question; `Effect::Quit` ends the app, not the click.
        let _ = workspace.update(cx, |_, window, cx| {
            window.on_window_should_close(cx, |window, cx| {
                if let Some(Some(workspace)) = window.root::<Workspace>() {
                    workspace.update(cx, |this, cx| this.ask_quit(window, cx));
                }
                false
            });
        });
        // Only the main window's closing quits.
        let main: gpui::AnyWindowHandle = workspace.into();
        cx.on_window_closed(move |cx| {
            if !cx.windows().contains(&main) {
                cx.quit();
            }
        })
        .detach();
        if hosting {
            cx.activate(true);
            // The return key works from any app, so it is only useful with hosting on.
            let name = std::env::var("OTTOSPACE_RETURN_KEY").unwrap_or_else(|_| "f18".into());
            let registered = hotkey::key_code(&name)
                .ok_or_else(|| "it is not one of f13-f20".to_string())
                .and_then(hotkey::register);
            // A key another app holds is said in the toast too: stderr is seen by nobody.
            let returns = registered.err().map(|err| format!("return key {} is off: {err}", name.to_uppercase()));
            if returns.is_none() {
                let _ = RETURN_KEY.set(name.to_uppercase());
            }
            let double = listen_double_cmd();
            // Pinches over ottospace's own windows, for the canvas and the code city.
            if let Err(err) = ottospace_mac::magnify::listen() {
                eprintln!("pinch is off: {err}");
            }
            // Keys the workspace window received, for `resized`: keys that never reached GPUI's view.
            if let Err(err) = ottospace_mac::app_input::listen() {
                eprintln!("input watch is off: {err}");
            }
            // Right Option alone, in ottospace's own windows: dictation's key.
            if let Err(err) = ottospace_mac::right_option::listen() {
                eprintln!("dictation's key is off: {err}");
            }
            // Caps Lock as the return key, if the user's settings ask: else a leftover goes.
            let on = config::get().settings.return_caps_lock == Some(true);
            let f = RETURN_KEY.get().filter(|_| on).and_then(|key| key.trim_start_matches('F').parse().ok());
            let caps = caps_return::start(f.and_then(ottospace_core::caps_return::caps_as));
            // The Dock hidden, if the user's settings ask: else a crashed run's leftover is put back.
            let dock = dock::start(config::get().settings.hide_dock == Some(true));
            let captures = collect::register_key(host_only.is_some());
            let notice: Vec<String> =
                returns.into_iter().chain(double).chain(caps).chain(dock).chain(captures).collect();
            if !notice.is_empty() {
                eprintln!("{}", notice.join("; "));
                let _ = workspace.update(cx, |this, _, cx| {
                    this.key_notice = Some(notice.join("; "));
                    cx.notify();
                });
            }
        }
        collect::sweep_drafts();
        agent_mode::sweep_looks();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_typed_pane_can_spend_an_early_draw_once() {
        let mut pending = Some((7, Instant::now()));
        assert!(!Workspace::take_echo(&mut pending, 8));
        assert!(Workspace::take_echo(&mut pending, 7));
        assert!(!Workspace::take_echo(&mut pending, 7));
        let mut stale = Some((7, Instant::now() - Duration::from_secs(1)));
        assert!(!Workspace::take_echo(&mut stale, 7));
        assert!(stale.is_none());
    }

    #[test]
    fn a_terminal_title_is_its_directory_then_its_program() {
        let home = Some("/Users/me");
        assert_eq!(terminal_title(Some("/Users/me/code/app-api"), Some("cargo test"), home), "app-api · cargo test");
        assert_eq!(terminal_title(Some("/Users/me/code/app-api"), None, home), "app-api");
        assert_eq!(terminal_title(Some("/Users/me"), None, home), "~");
        assert_eq!(terminal_title(Some("/"), Some("top"), home), "/ · top");
        assert_eq!(terminal_title(None, None, home), "");
    }

    #[test]
    fn version_line_names_the_commit_when_the_build_was_given_one() {
        assert_eq!(
            version_line("0.1.0", Some("a4a2582c0ffe"), Some("2026-11-12T08:09:00Z")),
            "ottospace 0.1.0 (a4a2582c0ffe, 2026-11-12T08:09:00Z)"
        );
        assert_eq!(version_line("0.1.0", Some("a4a2582c0ffe"), None), "ottospace 0.1.0 (a4a2582c0ffe)");
        assert_eq!(version_line("0.1.0", None, None), "ottospace 0.1.0 (local build)");
        assert_eq!(version_line("0.1.0", Some(""), Some("")), "ottospace 0.1.0 (local build)");
        // The short form.
        assert_eq!(version_tag("0.1.0", Some("a4a2582c0ffe")), "0.1.0 · a4a2582");
        assert_eq!(
            (version_tag("0.1.0", None), version_tag("0.1.0", Some(""))),
            ("0.1.0 · local".into(), "0.1.0 · local".into())
        );
    }

    /// Every command name the app accepts, read from serde's own error for an unknown one, so a
    /// new `Request` variant is in the list with no list to keep.
    fn request_names() -> Vec<String> {
        let error = serde_json::from_str::<Request>(r#"{"cmd":"?"}"#).expect_err("? is not a command").to_string();
        let names: Vec<String> = error.split('`').skip(3).step_by(2).map(String::from).collect();
        assert!(names.len() > 20, "could not read the command names from: {error}");
        names
    }

    /// Fails unless the app accepts `json` as a request. `who`: where the request is written.
    fn assert_parses(json: &str, who: &str) {
        let parsed: Result<Request, _> = serde_json::from_str(json);
        assert!(parsed.is_ok(), "{who} a request the app refuses: {json}: {:?}", parsed.err());
    }

    /// Every `ottospace ctl '<json>'` line in the socket's reference and the agent guide must be a
    /// request the app accepts, so neither can drift from the socket protocol.
    #[test]
    fn every_request_in_the_guides_parses() {
        let examples: Vec<&str> = [SOCKET_GUIDE, SKILL_GUIDE]
            .into_iter()
            .flat_map(str::lines)
            .filter_map(|line| line.trim().strip_prefix("ottospace ctl '"))
            .filter_map(|rest| rest.split_once('\'').map(|(json, _)| json))
            .collect();
        assert!(examples.len() > 20, "found {} examples", examples.len());
        for json in examples {
            assert_parses(json, "the guide shows");
        }
    }

    /// Every request the app accepts must have an example in the socket's reference. But `capture_start`,
    /// `repo_add` and `sneak_app_tree`: they answer only in a test run, and an agent must not learn
    /// them (see `AGENTS.md`).
    #[test]
    fn the_socket_reference_covers_every_request() {
        const TESTS_ONLY: [&str; 39] = [
            "desktop_fixture",
            "capture_start",
            "bug_start",
            "city_spin",
            "unhide",
            "typing_time",
            "city_under",
            "repo_add",
            "inspector_fixture",
            "sneak_app_tree",
            "comment_fixture",
            "comment_input",
            "calendar_call",
            "record_start",
            "record_stop",
            "listen_end",
            "app_fixture",
            "act_fixture",
            "ax_mode_fixture",
            "audio_probe_start",
            "audio_probe_stop",
            "zoom_press",
            "pinch",
            "modifier_flags",
            "option_key",
            "input_method",
            "window_width",
            "display_change",
            "ui_gallery",
            "window_fixture",
            "window_fixture_close",
            "slot_windows",
            "slot_make",
            "displays_set",
            "auth_answer",
            "app_activated",
            "side_rail",
            "ask_bar",
            "ask_front",
        ];
        // As a word: `pane_record_start` is not `record_start`.
        let word = |text: &str, name: &str| {
            text.match_indices(name).any(|(at, _)| !text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
        };
        assert!(TESTS_ONLY.iter().all(|name| !word(SOCKET_GUIDE, name) && !word(SKILL_GUIDE, name)));
        for name in request_names().into_iter().filter(|name| !TESTS_ONLY.contains(&name.as_str())) {
            assert!(SOCKET_GUIDE.contains(&format!(r#""cmd":"{name}""#)), "the reference has no example of `{name}`");
        }
    }

    /// A missing asset draws as nothing, with no error. Catch a renamed file here.
    #[test]
    fn every_rail_icon_is_embedded() {
        let icons = SECTIONS.iter().map(|(_, icon, _)| *icon).chain(SPLITS.iter().map(|(_, icon, ..)| *icon));
        let menu = ["icons/layout.svg", "icons/save-layout.svg", "icons/undo.svg", "icons/trash.svg", "icons/pin.svg"];
        for path in icons.chain([HOME_ICON, BUG_ICON]).chain(FILL_ICONS).chain(menu) {
            assert!(Assets.load(path).unwrap().is_some(), "{path} is not in Assets::load");
        }
    }

    /// Los Angeles: UTC-7 until 2026-11-01 09:00 UTC (2:00 PDT), UTC-8 after; UTC-8 until
    /// 2026-03-08 10:00 UTC (2:00 PST), UTC-7 after.
    #[test]
    fn the_day_starts_at_local_midnight_across_a_clock_change() {
        const H: i64 = 3_600_000;
        let (back, forward) = (1_793_523_600_000_i64, 1_772_964_000_000_i64);
        let la = |ms: i64| if (forward..back).contains(&ms) { -7 * H } else { -8 * H };
        // 2026-11-01 23:30 PST: the day began at 00:00 PDT (07:00 UTC), not 23:00 PST.
        assert_eq!(midnight_of((back + 22 * H + 30 * 60_000) as u64, la), (back - 2 * H) as u64);
        // 2026-03-08 23:00 PDT: the day began at 00:00 PST (08:00 UTC).
        assert_eq!(midnight_of((forward + 20 * H) as u64, la), (forward - 2 * H) as u64);
        // A day with no change: 04:00 PST began at 08:00 UTC.
        assert_eq!(midnight_of((back + 27 * H) as u64, la), (back + 23 * H) as u64);
    }

    /// The rail is drawn in the order the core moves through it.
    #[test]
    fn the_rail_is_drawn_in_the_cores_order() {
        let drawn: Vec<Section> = SECTIONS.iter().map(|(section, ..)| *section).collect();
        assert_eq!(drawn, ottospace_core::model::zones::SECTIONS);
    }
}

/// Applies `op` to agent `agent`'s memory file as it reads now, the user's edits kept, and writes
/// it whole in its place (a link: the file it points to). The text written.
fn memory_write(path: &Path, agent: &str, op: &ottospace_core::memory::Op) -> Result<String, String> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let most = ottospace_core::memory::FILE_MAX as u64 * 2;
    let text = match path.exists() {
        true => collect::read_plain(&path, most)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .ok_or("over 64 KB or not UTF-8: trim it")?,
        false => String::new(),
    };
    let text = ottospace_core::memory::apply(&text, agent, op)?;
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|name| name.to_str())) else {
        return Err("no folder".into());
    };
    config::write_private(dir, name, text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(text)
}
