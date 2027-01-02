//! Web panes: Chromium (CEF) renders each page offscreen and the pane draws its
//! frames, GPU surfaces as they come. The pane's pointer, wheel and keys reach the page.
//! Chromium starts only from the bundle `scripts/web-bundle` lays out: a bare binary has none.

use gpui::{AnyElement, IntoElement, MouseButton, ParentElement, Styled, div};
use ottospace_core::model::PaneId;
use ottospace_core::model::local_access::LocalTarget;
use ottospace_core::model::web::Page as OurPage;

use crate::look::rgb;
use crate::theme;

/// How a web pane's page is seen: its pane on show; drawn (on show, or recorded as if it were:
/// `Model::web_drawn`); live (`Model::web_paints`).
#[derive(Clone, Copy)]
pub(crate) struct Seen {
    pub(crate) shown: bool,
    pub(crate) drawn: bool,
    pub(crate) live: bool,
}

/// The file pickers web pages would have opened in a test run, which shows none (`counts.web_file_picks`).
pub(crate) static FILE_PICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The right-click menus the user would have been shown in a test run, which shows none (`counts.web_menus`).
pub(crate) static MENUS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The pointer over a web pane, as its page gets it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Pointer {
    Press {
        button: MouseButton,
        clicks: usize,
    },
    Release {
        button: MouseButton,
        clicks: usize,
    },
    /// A move, with the button held, if any.
    Move(Option<MouseButton>),
    /// Out of the pane.
    Leave,
    /// The wheel or trackpad, in points: positive `y` scrolls up.
    Wheel {
        x: f32,
        y: f32,
    },
}

/// An Edit menu command for a page, as ⌘C and the like press it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum WebEdit {
    Copy,
    Cut,
    Paste,
    SelectAll,
    Undo,
    Redo,
}

/// Where a conversation page is drawn: the shown conversation's place (the drawer, or its pane), or
/// another conversation pane on show, each its own page; or the new-task box's.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ChatHost {
    Talk,
    Pane(PaneId),
    Compose,
    /// Ask's card (`chat_page::ask_slip`).
    Ask,
    /// A waiting agent's card in a code city (`chat_page::city_card`).
    City,
}

impl ChatHost {
    /// Its name in the event log: never a pane's number.
    pub(crate) fn kind(self) -> &'static str {
        match self {
            ChatHost::Talk => "talk",
            ChatHost::Pane(_) => "pane",
            ChatHost::Compose => "box",
            ChatHost::Ask => "ask",
            ChatHost::City => "city",
        }
    }
}

/// Rung as a page paints, from Chromium's work: the workspace draws again.
pub(crate) static PAINTED: ottospace_mac::wake::Bell = ottospace_mac::wake::Bell::new();

/// A cookie to write into a profile (`cookie_import`): `domain` none for a host-only one, set
/// from `url`'s host; `expires` in seconds since 1970, none for a session cookie.
pub(crate) struct CookieOut {
    pub(crate) url: String,
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) domain: Option<String>,
    pub(crate) path: String,
    pub(crate) secure: bool,
    pub(crate) http_only: bool,
    pub(crate) same_site: ottospace_core::cookie_import::SameSite,
    pub(crate) expires: Option<u64>,
    /// Its domain as the profile keeps it (`host_key`: `.github.com`, or the host alone): a
    /// shadow is told from it.
    pub(crate) kept_as: String,
}

/// An import's writes done: landed, refused, and whether it stopped (no profile to write in).
pub(crate) struct Written {
    pub(crate) written: usize,
    pub(crate) refused: usize,
    pub(crate) fatal: bool,
}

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

pub(crate) use cef_pages::{Pages, before_shutdown, load};

/// A DevTools pane: its pane, the web pane it inspects, on show, focused.
pub(crate) type Tools = (ottospace_core::model::PaneId, ottospace_core::model::PaneId, bool, bool);

/// A page of ottospace's own (`Kind::Page`): its pane, its file (loaded as `page_url`, the only
/// address it loads; None: its file is not there), on show, focused, and which it is.
pub(crate) type Local = (PaneId, Option<std::path::PathBuf>, bool, bool, OurPage);

/// The one address page `page`, of file `path`, loads: an app's on a host of its own, so an origin of its own.
fn page_url(page: &OurPage, path: &std::path::Path) -> String {
    match page {
        OurPage::App { id } => format!("{APP}{id}/index.html"),
        OurPage::Sealed { .. } => local_url(path).replacen(LOCAL, SEALED, 1),
        // A desktop has no file: `sync` is given its address.
        OurPage::Report { .. } | OurPage::Steps { .. } | OurPage::File { .. } | OurPage::Desktop { .. } => {
            local_url(path)
        }
    }
}

/// `page_url`'s as it is opened: an app's host is new each time, so what one document left in Chromium's own stores
/// (`localStorage`) no other reads, whatever it may ask of the network. `n`: 16 hex digits. `a-`: a host that ends in a
/// number (`2048`) is no host.
fn opened_url(page: &OurPage, path: &std::path::Path, n: &str) -> String {
    let url = page_url(page, path);
    url.strip_prefix(APP).map(|rest| format!("{APP}{n}.a-{rest}")).unwrap_or(url)
}

/// App address `url` (`opened_url`) as opened once more: another host.
fn opened_again(url: &str, n: &str) -> Option<String> {
    Some(format!("{APP}{n}{}", url.strip_prefix(APP)?.get(16..)?))
}

/// Whether `opened` (`opened_url`) is a page of `url` (`page_url`).
fn opened_as(opened: &str, url: &str) -> bool {
    match (opened.strip_prefix(APP), url.strip_prefix(APP)) {
        (Some(opened), Some(url)) => opened.get(16..).and_then(|rest| rest.strip_prefix(".a-")) == Some(url),
        _ => opened == url,
    }
}

/// How an app's address starts (`page_url`).
const APP: &str = "ottospace://app-";

thread_local! {
    /// The panes whose page the user, or a task, typed or clicked in, or sent elsewhere, since an app's link last went
    /// there (`used`). By pane, not page: a page opened again forgets nothing.
    static USED: std::cell::RefCell<std::collections::HashSet<ottospace_core::PaneId>> = Default::default();
}

fn use_now(pane: ottospace_core::PaneId) {
    USED.with_borrow_mut(|used| used.insert(pane));
}

/// A click or ↵ of the user's in an app's page, as ottospace handed it over.
#[derive(Clone)]
pub(crate) struct Click {
    at: std::time::Instant,
    /// The document it was in, and the page's turn then (`Frame.turn`).
    doc: String,
    turn: u64,
    /// With ⌘.
    pub cmd: bool,
}

/// Whether what web pane `pane` shows is the user's by now: a link of an app's no longer takes its place.
pub(crate) fn used(pane: ottospace_core::PaneId) -> bool {
    USED.with_borrow(|used| used.contains(&pane))
}

pub(crate) fn unused(pane: ottospace_core::PaneId) {
    USED.with_borrow_mut(|used| used.remove(&pane));
}

/// Whether page of ours `url` is an app's: it loads nothing else, opens no link, and asks (`applets`).
fn is_app(url: &str) -> bool {
    url.starts_with(APP)
}

/// How a sealed page's address starts (`page_url`): not `LOCAL`, so nothing beside it is served.
const SEALED: &str = "ottospace://sealed";

/// Whether page of ours `url` is a machine's, sealed: it loads nothing else and opens no link.
fn is_sealed(url: &str) -> bool {
    url.starts_with(SEALED)
}

/// Whether `url` is a machine's page as a file: no web pane goes there, nor a frame in one, by a link either.
fn file_sealed(url: &str) -> bool {
    let Some(path) = url.get(..7).filter(|scheme| scheme.eq_ignore_ascii_case("file://")).map(|_| &url[7..]) else {
        return false;
    };
    // One that does not decode is refused: unknown.
    let Some(path) = ottospace_core::links::decode(path.split(['?', '#']).next().unwrap_or_default()) else {
        return true;
    };
    let sealed = ottospace_core::model::web::sealed;
    sealed(&path) || std::fs::canonicalize(&path).is_ok_and(|real| sealed(&real.to_string_lossy()))
}

/// What an app's page, or a sealed one, may do, told Chromium with it: its own inline scripts and styles, `data:`
/// parts, nothing from anywhere else.
const APP_POLICY: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; \
     font-src data:; media-src data:; form-action 'none'; base-uri 'none'";

/// Gives an app the theme's colours in place.
pub(crate) fn theme_script() -> String {
    format!("window.__ottoTheme({})", serde_json::json!(ottospace_core::applets::css(crate::look::theme())))
}

/// How an app looks until it says otherwise.
const PARTS: &str = include_str!("../assets/applet/parts.css");

/// What comes before an app's own page: `taloplex`, the theme's colours, then the sizes and parts, which no theme changes.
/// `doc` names this document, by which its asks are known; `design`: it is loaded in Design.
fn app_head(theme: &ottospace_core::theme::Theme, doc: &str, design: bool) -> String {
    let otto = include_str!("../assets/applet/otto.js");
    let rest = format!("<script>{otto}</script>{}", app_style(theme));
    // Its lines, so that an error's is told as the app's own file has it.
    let above = rest.matches('\n').count();
    let says =
        format!("<script>window.__ottoDoc=\"{doc}\";window.__ottoLoad={design};window.__ottoAbove={above}</script>");
    format!("<!doctype html><meta charset=utf-8>{says}{rest}")
}

/// The theme's colours (`theme_script` replaces them), then the sizes and parts.
fn app_style(theme: &ottospace_core::theme::Theme) -> String {
    let (css, sizes) = (ottospace_core::applets::css(theme), ottospace_core::applets::sizes());
    format!("<style id=otto-theme>{css}</style><style>@layer taloplex {{ {sizes}{PARTS} }}</style>")
}

/// The page of `steps.jsonl` (`lines`), `Page::Steps`: the steps as they were read.
fn steps_page(theme: &ottospace_core::theme::Theme, lines: &[u8]) -> String {
    let (page, steps) = (include_str!("../assets/steps/page.html"), crate::audit::script(lines));
    format!("<!doctype html><meta charset=utf-8>{}{page}<script>{steps}</script>", app_style(theme))
}

/// The most a page of ours reads of its file.
pub(crate) const MAX_PAGE: u64 = 16 << 20;

/// Where `local_url` puts a page's file.
const LOCAL: &str = "ottospace://local";

/// `path` as the `ottospace:` URL its page loads (`cef_pages::Served`), as Chromium writes it: each
/// byte but letters, digits, `-._~/` escaped (`/a b/r.html` → `ottospace://local/a%20b/r.html`).
pub(crate) fn local_url(path: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut url = String::from(LOCAL);
    for &b in path.as_os_str().as_bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => url.push(b as char),
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

/// Where an image or video beside a page of ours is served from (`beside_image`, `beside_video`): a
/// host of its own, so the page draws it but cannot read its pixels back (a canvas of it is tainted).
const IMAGES: &str = "ottospace://image";

/// An image beside a page of ours (`allowed`, its `local_url`): `url` in the page's folder or one
/// under it, named as an image, at `LOCAL` (the page's own relative link: `<img src="shot.png">`) or
/// `IMAGES` (where that is sent). Its file and type. No `..`, `?` or empty segment.
pub(crate) fn beside_image(allowed: &str, url: &str) -> Option<(std::path::PathBuf, &'static str)> {
    beside(allowed, url, &IMAGE_TYPES)
}

/// A video beside a page of ours, as `beside_image` finds an image: `clip.mp4`. Its file and type.
pub(crate) fn beside_video(allowed: &str, url: &str) -> Option<(std::path::PathBuf, &'static str)> {
    beside(allowed, url, &VIDEO_TYPES)
}

/// A Range header's one span in a file of `len` bytes, its first and last byte, as CEF reads it:
/// `bytes=A-` or `bytes=A-B` (cut at the end). None: none CEF skips for (a suffix, several, none),
/// or one starting past the end.
pub(crate) fn byte_range(header: &str, len: u64) -> Option<(u64, u64)> {
    let spans = header.trim().strip_prefix("bytes")?.trim_start().strip_prefix('=')?;
    let (first, last) = spans.trim().split_once('-').filter(|_| !spans.contains(','))?;
    let first: u64 = first.trim().parse().ok()?;
    let last = match last.trim() {
        "" => len.checked_sub(1)?,
        last => last.parse::<u64>().ok()?.min(len.checked_sub(1)?),
    };
    (first <= last).then_some((first, last))
}

/// An image's type by its name's extension (lower case).
const IMAGE_TYPES: [(&str, &str); 7] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("svg", "image/svg+xml"),
];

/// A video's type by its name's extension (lower case).
const VIDEO_TYPES: [(&str, &str); 4] =
    [("mp4", "video/mp4"), ("m4v", "video/mp4"), ("webm", "video/webm"), ("mov", "video/quicktime")];

/// A file beside a page of ours named as one of `types`: its file and type.
fn beside(allowed: &str, url: &str, types: &[(&str, &'static str)]) -> Option<(std::path::PathBuf, &'static str)> {
    let url = url.split('#').next()?;
    let rest = url.strip_prefix(LOCAL).or_else(|| url.strip_prefix(IMAGES))?;
    let dir = allowed.strip_prefix(LOCAL)?.rsplit_once('/')?.0;
    let below = rest.strip_prefix(dir)?.strip_prefix('/')?;
    let (path, below) = (ottospace_core::links::decode(rest)?, ottospace_core::links::decode(below)?);
    let odd = |segment: &str| segment.is_empty() || segment == "." || segment == "..";
    if rest.contains('?') || path.contains('\0') || below.split('/').any(odd) {
        return None;
    }
    let ext = below.rsplit_once('.')?.1.to_ascii_lowercase();
    let mime = types.iter().find(|(name, _)| *name == ext)?.1;
    Some((path.into(), mime))
}

/// Whether `image` (`beside_image`'s, or `beside_video`'s) really is in page `allowed`'s folder or under it: no symlinked
/// folder between them leads out.
pub(crate) fn really_beside(allowed: &str, image: &std::path::Path) -> bool {
    let page = allowed.strip_prefix(LOCAL).and_then(ottospace_core::links::decode).map(std::path::PathBuf::from);
    let folder = page.as_deref().and_then(std::path::Path::parent).and_then(|dir| std::fs::canonicalize(dir).ok());
    let real = std::fs::canonicalize(image).ok();
    folder.zip(real).is_some_and(|(folder, real)| real.starts_with(folder))
}

/// Whether a local page may load `url`: its own file (a `#` part aside) or a `data:` URL; nothing
/// else, so a report reaches no network and no other file.
pub(crate) fn local_allows(allowed: &str, url: &str) -> bool {
    let own = url.split('#').next() == Some(allowed);
    own || url.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
}

/// A desktop's page (`Page::Desktop`): its pane, its address (`http://127.0.0.1:<port>/<secret>/…`), on show.
pub(crate) type Desk = (PaneId, String, bool);

/// Where desktop page `page` is, up to its secret, and its port: all it loads is under it.
fn desk_base(page: &str) -> Option<(String, u16)> {
    let url = url::Url::parse(page).ok()?;
    let (port, secret) = (url.port()?, url.path_segments()?.next().filter(|s| !s.is_empty())?);
    Some((format!("127.0.0.1:{port}/{secret}/"), port))
}

/// Whether desktop page `page` may load `url`: what is under its secret, or its own `data:` and `blob:`.
pub(crate) fn desk_allows(page: &str, url: &str) -> bool {
    let Some((base, port)) = desk_base(page) else { return false };
    let under = ["http://", "ws://"].iter().any(|s| url.strip_prefix(s).is_some_and(|rest| rest.starts_with(&base)));
    under || url.starts_with("data:") || url.starts_with(&format!("blob:http://127.0.0.1:{port}/"))
}

/// Whether a report page may load `url`: `local_allows`, or, as a `part` of it (an image, a font, a
/// stylesheet, a video: never a script, fetch, beacon, prefetch or frame), `https:` on port 443 from
/// a public host. Never plain `http:`, nor a host of this machine or its network
/// (`https://127.0.0.1/`, `https://router.local/`), which untrusted markup copied into a report
/// could otherwise reach. A public name that resolves to a private address still passes.
pub(crate) fn report_loads(allowed: &str, url: &str, part: bool) -> bool {
    local_allows(allowed, url)
        || part
            && url::Url::parse(url).is_ok_and(|url| {
                url.scheme() == "https"
                    && url.port_or_known_default() == Some(443)
                    && url.host().is_some_and(public_host)
            })
}

/// A host outside this machine and its network: a name of two labels or more but a local suffix's,
/// or a public address (`calendar::public_address`). The parser reads `2130706433` and `0x7f.1` as
/// 127.0.0.1.
fn public_host(host: url::Host<&str>) -> bool {
    use ottospace_core::calendar::public_address;
    match host {
        url::Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            let local = [".localhost", ".local", ".home.arpa", ".internal", ".lan", ".localdomain"]
                .iter()
                .any(|end| name.ends_with(end));
            name.contains('.') && !local
        }
        url::Host::Ipv4(ip) => public_address(ip.into()),
        url::Host::Ipv6(ip) => public_address(ip.into()),
    }
}

/// What a page said of loading from this Mac or the local network (`Pages::take_local`).
pub(crate) enum LocalSaid {
    /// Chromium's prompt `id`; `users`: the user took the page where it is (`Guard::users_page`).
    Ask { id: u64, site: String, target: LocalTarget, users: bool },
    /// Chromium withdrew it.
    Gone { id: u64 },
    /// Whether its profile keeps an answer for its site.
    Kept(bool),
}

/// A DevTools method's result, as JSON, once the page answers; Err: its error, as JSON.
pub(crate) type Answer = std::sync::mpsc::Receiver<Result<Vec<u8>, Vec<u8>>>;

/// A web pane's page for `Pages::records`: its `Network` on, its requests kept, and where its bodies are.
pub(crate) struct Recorded {
    pub pane: PaneId,
    pub on: bool,
    pub record: bool,
    pub bodies: Option<ottospace_core::agent_mode::Devtools>,
}

/// What `Pages::listen` keeps: the console's errors and warnings, or the script contexts. Never
/// both: a page's 1,000 warnings would push its context out.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Hear {
    Console,
    Contexts,
}

mod cef_pages {
    use std::{cell::RefCell, collections::HashMap, rc::Rc};

    use cef::{args::Args, *};
    use core_foundation::base::TCFType;
    use core_video::pixel_buffer::{CVPixelBuffer, CVPixelBufferRef};
    use gpui::{
        AnyElement, IntoElement, Keystroke, Modifiers, MouseButton, ObjectFit, ParentElement, Pixels, Point, Styled,
        canvas, div, prelude::*, px, surface,
    };
    use ottospace_core::agent_mode::WebReach;
    use ottospace_core::model::PaneId;
    use ottospace_core::model::local_access::{LocalAnswer, LocalTarget};
    use ottospace_core::model::web::{PageStop, RendererEnd};

    use super::{ChatHost, Pointer, WebEdit, unavailable};

    /// How Chromium says a renderer ended, as the core reads it (`PageStop`).
    fn renderer_end(status: TerminationStatus, code: i32) -> RendererEnd {
        match status {
            TerminationStatus::ABNORMAL_TERMINATION => RendererEnd::exited(code),
            TerminationStatus::PROCESS_WAS_KILLED => RendererEnd::Killed(RendererEnd::signal(code)),
            TerminationStatus::PROCESS_CRASHED => RendererEnd::Crashed(RendererEnd::signal(code)),
            TerminationStatus::PROCESS_OOM => RendererEnd::OutOfMemory,
            TerminationStatus::LAUNCH_FAILED => RendererEnd::NotLaunched,
            _ => RendererEnd::Other(code),
        }
    }

    /// How far the pointer may go between a click's press and release, in points: further is a drag.
    const CLICK: f64 = 8.;

    /// What a page's render handler writes and its pane reads; both on the main thread.
    struct Frame {
        /// The address its pane was last sent to (the user's, `web_go`'s, `web_open`'s): a certificate
        /// error there, on this Mac, passes (`ax_web::certificate_passes`).
        asked: Option<String>,
        /// The pane's size in points, as `view_rect` tells Chromium.
        size: (i32, i32),
        /// Its top-left in the window: a pointer's place is from there.
        origin: Point<Pixels>,
        /// The `NSView` of the window that draws it: a right-click's menu opens there.
        view: *mut std::ffi::c_void,
        /// The wheel's fraction of a point not yet sent: a slow trackpad's 0.3s add up.
        wheel: (f32, f32),
        /// The pointer's shape the page asks for over itself (a link's hand, a field's I-beam).
        cursor: gpui::CursorStyle,
        /// A popup's place over the page (a `<select>`'s list), in points, while it shows, and
        /// its newest frame: Chromium paints it apart from the page.
        popup: Option<(Rect, Option<CVPixelBuffer>)>,
        /// A drag the page started (`start_dragging`), followed by the pane's pointer until let go.
        drag: Option<Dragging>,
        /// Where the page went since the workspace last looked (`Pages::take_went`).
        went: Option<String>,
        /// Chromium's prompts to load from this Mac or the local network, until answered, and what
        /// the workspace has not heard of them yet (`Pages::take_local`).
        prompts: Vec<(u64, String, Live<PermissionPromptCallback>)>,
        local_said: Vec<super::LocalSaid>,
        /// The conversation page's messages not yet taken (`Pages::chat_take`).
        posted: Vec<(String, std::time::Instant)>,

        scale: f32,
        /// Chromium's newest frame, copied into a buffer of ours (`Copier`).
        surface: Option<CVPixelBuffer>,
        /// When it came: an echo is timed to the first frame after the page drew it.
        painted: Option<std::time::Instant>,
        /// Its paints so far, and whether it is the conversation's page (`chat_trace`).
        seq: u64,
        /// `surface` is our copy (`Copier`), not Chromium's own, reused once its paint returns.
        copied: bool,
        /// The scale `surface` was painted at: drawn at its own size on a display of another.
        painted_scale: f32,
        /// Paints fitted in the page's old size since the last that was not (`SKIPS`).
        skipped: u8,
        /// The paints so far when its main frame last committed a web address (http, https): a
        /// recording takes only paints after it, never a local file's left on show. None: not on one.
        web_since: Option<u64>,
        /// Live off show, for a task (`paints`): its paints wake no one.
        behind: bool,
        /// Its pane is not on show, recorded or not: it opens no file picker (`Files`).
        off_show: bool,
        chat: bool,
        /// The conversation's page draws on the app's begin frames (`pace`): those still to send,
        /// one a refresh, while a change settles; something on it moves (its own word); the refresh the
        /// last was due at (`pace`), and when it went.
        train: u32,
        moving: bool,
        begun: Option<std::time::Instant>,
        sent: Option<std::time::Instant>,
        /// Begin frames sent since a change no paint has followed yet: sent on, a refresh apart,
        /// until one does (`WAIT`). Chromium serves one at a time and its display may wait for
        /// the renderer (a resize, a slow raster): a frame begun too soon shows nothing.
        waiting: Option<Waited>,
        /// How often its picture was asked for again after `WAIT` with none of its size (`ASKS`).
        asks: u8,
        /// Its conversation is not drawn yet (`chat_await`): owed a paint, whatever its size.
        awaited: bool,
        /// How many asks in its script answered the first (`ALIVE`).
        alive: Option<u8>,
        /// Opened in a lost page's place, no whole picture yet: not opened again (a slow Mac).
        again: bool,
        /// A test run's lost page (`frames_lost`).
        mute: bool,
        /// `size` is its place's, laid out: not the size it opened at.
        laid: bool,
        /// Its renderer ended (`Local`, `Certs`): shown no more, but its stop.
        stopped: Option<PageStop>,
        /// Its paints are dropped, the last picture up (`applet_show`).
        held: bool,
        /// A task left the pointer on a node (a `hover` step): `Some(true)` once the user's own ended it.
        hover: Option<bool>,
        /// Whose right-click a menu is (`Menus`): a task's is refused, the user's opens.
        presses: ottospace_core::web_steps::RightPresses,
        /// The user's last click or ↵ in an app's page, until it opens something (`Pages::applet_clicked`), another key or
        /// press comes, or the page loads anew.
        clicked: Option<super::Click>,
        /// Where the user's left button went down in an app's page, in which document: a click once it is let go there.
        pressed: Option<(Point<Pixels>, String)>,
        /// The first press of a double click was in this page, as it is now: one on the dialog over it makes the second
        /// no click of the page's.
        began: bool,
        /// Goes up as the page loads anew, and as its dialog is answered: a click before is for nothing after.
        turn: u64,
        /// Its main page loads another: the one on show can still be clicked until that one is there.
        loads: bool,
        /// A task's hold on it: each step of a navigation checked at its profile's reach.
        guard: Guard,
    }

    impl Frame {
        /// A click before now is for nothing after.
        fn turned(&mut self) {
            self.turn += 1;
            (self.clicked, self.pressed, self.began) = (None, None, false);
        }
    }

    /// While a task holds a page (`Model::web_guard`), each step of its navigations (a redirect, a
    /// script's, the task's click) is checked at `reach` (`ax_web::hop`); the user's own never.
    #[derive(Default)]
    struct Guard {
        reach: Option<WebReach>,
        /// Shared with its frames' requests, held on Chromium's IO thread (`Framed`).
        checked: Shared,
        /// The user's last address or ‹ › ↻, their last click or key in the page; the task's last act
        /// (`Pages::devtools`).
        ui_at: Option<std::time::Instant>,
        user_at: Option<std::time::Instant>,
        task_at: Option<std::time::Instant>,
        /// A task ran script in this pane's page (`Pages::scripted`): what a click there does may be the
        /// script's, so a click makes no navigation the user's. Never cleared: Back may bring that
        /// document back, and what it stored outlives it.
        scripted: bool,
        /// The main frame's navigation under way is the user's: its redirects are too.
        users: bool,
        /// Checked already (a task's `web_go`, a looked-up name): let through once.
        cleared: Option<String>,
        /// The page's own steps held for their names' lookups (each numbered), at most `HELD`; one
        /// lookup at a time, oldest first (`asking`: its number).
        held: Vec<Held>,
        asking: Option<u64>,
        count: u64,
        looked: std::sync::Arc<std::sync::Mutex<Option<(u64, Vec<std::net::IpAddr>)>>>,
        /// The file the pane shows (`open_file`'s, the user's): it alone of `file:` reloads.
        file: Option<String>,
        /// Why the main frame's last step was stopped, until one goes: a read says it (`Pages::refused`).
        refused: Option<&'static str>,
        /// Why the page was left for a blank one (`came`), until the next goes elsewhere.
        left: Option<&'static str>,
        /// Whose the page is: the user's navigation's, or the page's first (a restored one, a link the
        /// user opened). Its responses are not checked (`came`), but a task's `web_open`'s first.
        own: Option<Own>,
        /// The page's first navigation is still to come.
        fresh: bool,
        /// A task's `web_open` made the pane (`Pages::guard`).
        opened: bool,
    }

    thread_local! {
        /// Panes whose first address the user gave before their page opened (`Pages::load`), and when.
        static FIRST: RefCell<HashMap<PaneId, std::time::Instant>> = RefCell::new(HashMap::new());
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Own {
        User,
        First,
    }

    struct Held {
        number: u64,
        url: String,
        host: String,
    }

    /// A page's `Guard::reach`, and the names whose answers passed, at which reach and when: a step to
    /// one goes at once.
    #[derive(Default)]
    struct Checked {
        reach: Option<WebReach>,
        hosts: Vec<(String, WebReach, std::time::Instant)>,
    }

    type Shared = std::sync::Arc<std::sync::Mutex<Checked>>;

    impl Checked {
        fn of(shared: &Shared) -> std::sync::MutexGuard<'_, Self> {
            shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        }

        fn knows(&self, host: &str, reach: WebReach) -> bool {
            self.hosts.iter().any(|(h, r, at)| h == host && *r == reach && at.elapsed() < HOST_CHECKED)
        }

        /// Name `host`'s answers passed at `reach`: its steps go for a while.
        fn passed(&mut self, host: String, reach: WebReach) {
            self.hosts.retain(|(h, r, at)| !(*h == host && *r == reach) && at.elapsed() < HOST_CHECKED);
            self.hosts.push((host, reach, std::time::Instant::now()));
        }
    }

    /// The most steps held for lookups at once: past it, a step to an unchecked name is stopped.
    const HELD: usize = 8;

    /// How long a name's answers stand for its next steps.
    const HOST_CHECKED: std::time::Duration = std::time::Duration::from_secs(60);

    impl Guard {
        /// Where the user took it: their navigation, or the page's first but a task's `web_open`'s.
        fn users_page(&self) -> bool {
            match self.own {
                Some(Own::User) => true,
                Some(Own::First) => !self.opened,
                None => false,
            }
        }

        /// A step to `url`: go (0) or stop (1, Chromium's answer). A GET to a name not
        /// checked lately stops and is looked up; its answers passing, the page goes there
        /// (`Pages::looked`).
        fn step(&mut self, url: &str, redirect: bool, (get, gesture): (bool, bool)) -> ::std::os::raw::c_int {
            use ottospace_core::ax_web::{Hop, Lately, NEVER, hop, users_hop};
            let now = std::time::Instant::now();
            let ago = |at: Option<std::time::Instant>| at.map(|at| now - at);
            let lately = Lately { ui: ago(self.ui_at), input: ago(self.user_at), task: ago(self.task_at) };
            let users = users_hop(redirect, self.users, gesture && !self.scripted, lately);
            // Their click in a page a task scripted: checked, but its form goes to a name not checked yet.
            let clicked = !redirect && users_hop(false, false, gesture, lately);
            let cleared = self.cleared.as_deref().is_some_and(|c| ottospace_core::ax_web::same_address(c, url));
            if self.left.is_some() && url == "about:blank" {
                return 0;
            }
            if !redirect {
                // A new navigation: steps held for lookups are dropped, never loaded after it.
                (self.users, self.cleared, self.left) = (users, None, None);
                self.held.clear();
                let first = std::mem::take(&mut self.fresh);
                self.own = if users { Some(Own::User) } else { first.then_some(Own::First) };
            }
            let Some(reach) = self.reach else {
                self.refused = None;
                return 0;
            };
            // The file the pane shows, reloaded: any other `file:` is stopped below.
            if self.file.as_deref() == Some(url) {
                self.refused = None;
                return 0;
            }
            let step = hop(url, reach);
            let stop = match step {
                // Never a metadata service or the like, but where the user (or `web_go`) sent it.
                Hop::Stop(NEVER) if !cleared => Some(NEVER),
                _ if users || cleared => None,
                Hop::Go => None,
                Hop::Stop(why) => Some(why),
                Hop::Look(host) => {
                    let known = Checked::of(&self.checked).knows(&host, reach);
                    match (known, get && self.held.len() < HELD) {
                        (true, _) => None,
                        (false, true) => {
                            self.look(url, host);
                            return 1;
                        }
                        // The user's sign-in: stopped, it would be a dead button. Its response's address
                        // is checked (`came`); the script could have sent the form itself.
                        (false, false) if clicked && !get => None,
                        (false, false) => Some(UNCHECKED),
                    }
                }
            };
            self.refused = stop;
            stop.map_or(0, |_| 1)
        }

        /// A step of a frame within the page: go or stop, never the user's (they navigate the page, not its
        /// frames). To a name not checked it goes, its request held (`Framed`). `page`: what the main frame shows.
        fn frame_step(&self, url: &str, page: &str) -> ::std::os::raw::c_int {
            use ottospace_core::ax_web::{Hop, frame_hop};
            self.reach.is_some_and(|reach| matches!(frame_hop(url, page, reach), Hop::Stop(_))).into()
        }

        /// A step held for its name's lookup, off the main thread, one at a time.
        fn look(&mut self, url: &str, host: String) {
            self.count += 1;
            self.held.push(Held { number: self.count, url: url.to_string(), host });
            self.ask();
        }

        fn ask(&mut self) {
            let Some(next) = self.held.first().filter(|_| self.asking.is_none()) else { return };
            let (number, host, looked) = (next.number, next.host.clone(), self.looked.clone());
            self.asking = Some(number);
            std::thread::spawn(move || {
                let found = look_up(&host);
                if let Ok(mut slot) = looked.lock() {
                    *slot = Some((number, found));
                }
                super::PAINTED.ring();
            });
        }
    }

    /// A form sent to a name not checked yet, or past `HELD`: refused, not looked up (a second load
    /// would lose a form's body).
    const UNCHECKED: &str = "sent to a host not checked yet: open its page first (web_go)";

    struct Dragging {
        data: Live<DragData>,
        /// What the page lets the drag do (copy, move, link).
        allowed: DragOperationsMask,
        /// What a drop here would do, as the page says (`update_drag_cursor`).
        now: DragOperationsMask,
        /// Over the page: it hears the drag's moves and its drop.
        inside: bool,
    }

    pub(crate) struct Page {
        /// The theme a report in our colours was loaded in (`look::id`).
        theme: Option<usize>,
        browser: Live<Browser>,
        frame: Rc<RefCell<Frame>>,
        /// Told Chromium it is not on show: it paints nothing meanwhile.
        hidden: bool,
        /// Told Chromium it has the keyboard.
        focused: bool,
        /// The profile it was opened in (none: the default): another, and it opens again.
        profile: Option<String>,
        /// Its DevTools answers' listener (`Pages::devtools`), from the first ask.
        tools: Option<Live<Registration>>,
        /// Its DevTools asks not answered yet, by id: dropped with the page, which wakes their askers.
        asked: Vec<i32>,
        /// A DevTools pane's: the browser of the page it inspects, by its identifier. It closes with it.
        inspects: Option<i32>,
        /// A page of ottospace's own (`Kind::Page`): the one address it loads.
        local: Option<String>,
        /// A DevTools pane's tie to that page (`devtools_bridge`), its connection last heard, and its
        /// listener there: the page's events and this link's answers, to its DevTools.
        relay: Option<(crate::devtools_bridge::Link, u64, Option<Live<Registration>>)>,
    }

    impl Page {
        /// `script` run in its main frame.
        fn run(&self, script: &str) {
            if let Some(frame) = self.browser.main_frame() {
                frame.execute_java_script(Some(&script.into()), None, 0);
            }
        }
    }

    /// The most paints in a row `skip` leaves out.
    const SKIPS: u8 = 10;

    impl Frame {
        /// Its newest paint is of its size, at its scale: drawn, it is not stretched.
        fn fits(&self) -> bool {
            let Some(surface) = self.surface.as_ref() else { return false };
            // As `view_rect` gives it: one point at least.
            let want = |points: i32| (points.max(1) as f32 * self.scale).round() as i64;
            let near = |got: usize, points: i32| (got as i64 - want(points)).abs() <= 1;
            near(surface.get_width(), self.size.0) && near(surface.get_height(), self.size.1)
        }

        /// Asked `LOST` times since its script answered (`HUNG` in all), its conversation still not
        /// drawn: opened again, once. Never one drawn already: its scroll and selection are its own.
        fn lost(&self) -> bool {
            let limit = self.alive.map_or(HUNG, |at| (at + LOST).min(HUNG));
            self.awaited && !self.again && self.asks >= limit
        }

        /// No begin frame reaches it and no paint of it counts: once laid out, or from its start if opened
        /// again.
        fn muted(&self) -> bool {
            self.mute && (self.laid || self.again)
        }

        /// Laid out, and its newest paint is not its whole picture (`fits`; `skip`): one is to come.
        fn owed(&self) -> bool {
            self.laid && (self.awaited || self.skipped > 0 || !self.fits())
        }
    }

    /// Chromium reads the page's size and scale again (`view_rect`, `screen_info`).
    fn resync(host: &BrowserHost) {
        host.notify_screen_info_changed();
        host.was_resized();
    }

    #[derive(Default)]
    pub(crate) enum Pages {
        /// Not started yet.
        #[default]
        Idle,
        /// Why no page is drawn: a test run (`TEST_RUN`), no framework beside the app (`NO_FRAMEWORK`),
        /// or it did not start.
        Off(&'static str),
        Running(HashMap<PaneId, Page>),
    }

    const TEST_RUN: &str = "A test run starts no browser";
    const NO_FRAMEWORK: &str = "Chromium is not beside this app: run the bundle scripts/web-bundle makes";

    #[derive(Clone)]
    struct Host;

    /// A test's made-up names and what looking each up answers (`OTTOSPACE_E2E_WEB_NAMES`).
    fn test_names() -> Vec<(String, std::net::IpAddr)> {
        let names = std::env::var_os("OTTOSPACE_E2E").and_then(|_| std::env::var("OTTOSPACE_E2E_WEB_NAMES").ok());
        let names = names.unwrap_or_default();
        let named = |name: &str| name.split_once('=').and_then(|(host, ip)| Some((host.to_string(), ip.parse().ok()?)));
        names.split(',').filter_map(named).collect()
    }

    /// `host`'s addresses (it may take long: never on the main thread, nor Chromium's).
    fn look_up(host: &str) -> Vec<std::net::IpAddr> {
        use std::net::ToSocketAddrs;
        match test_names().into_iter().find(|(name, _)| name == host) {
            Some((_, ip)) => vec![ip],
            None => (host, 0).to_socket_addrs().map(|found| found.map(|a| a.ip()).collect()).unwrap_or_default(),
        }
    }

    wrap_app! {
        struct HostApp { pumper: BrowserProcessHandler }

        impl App {
            fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
                Some(self.pumper.clone())
            }

            fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
                crate::web_scheme::register(registrar);
            }

            fn on_before_command_line_processing(
                &self,
                _process_type: Option<&CefStringUtf16>,
                command_line: Option<&mut CommandLine>,
            ) {
                // No keychain prompt for Chromium's own storage.
                if let Some(line) = command_line {
                    line.append_switch(Some(&"use-mock-keychain".into()));
                    // No copy of the app per launch (`X/<bundle id>.code_sign_clone`): a killed run leaks ~400 MB.
                    // No least window size for a file picker (400x300, against pop-ups that hide it): a pane is
                    // as narrow as the user made it, and its page's upload button did nothing.
                    const OFF: &str = "MacAppCodeSignClone,FileChooserMinWindowSize";
                    // Added to CEF's own list (`LensOverlay`, ..): a second switch would replace it.
                    let name: CefString = "disable-features".into();
                    let had = CefString::from(&line.switch_value(Some(&name))).to_string();
                    let value = if had.is_empty() { OFF.to_string() } else { format!("{had},{OFF}") };
                    line.remove_switch(Some(&name));
                    line.append_switch_with_value(Some(&name), Some(&value.as_str().into()));
                    // A test's page server on this Mac taken as one on the internet (`127.0.0.1:8080=public`).
                    if std::env::var_os("OTTOSPACE_E2E").is_some()
                        && let Ok(spaces) = std::env::var("OTTOSPACE_E2E_WEB_SPACES")
                    {
                        let name: CefString = "ip-address-space-overrides".into();
                        line.append_switch_with_value(Some(&name), Some(&spaces.as_str().into()));
                    }
                    // A test's made-up names: Chromium finds each on this Mac.
                    let rules: Vec<_> = test_names().iter().map(|(host, _)| format!("MAP {host} 127.0.0.1")).collect();
                    if !rules.is_empty() {
                        let name: CefString = "host-resolver-rules".into();
                        line.append_switch_with_value(Some(&name), Some(&rules.join(",").as_str().into()));
                    }
                }
            }
        }
    }

    wrap_browser_process_handler! {
        struct Pumper { host: Host }

        impl BrowserProcessHandler {
            // Chromium has work in `delay_ms`; asked on any thread.
            fn on_schedule_message_pump_work(&self, delay_ms: i64) {
                schedule(delay_ms);
            }
        }
    }

    wrap_request_context_handler! {
        struct Ready { host: Host, shuts: Option<(String, std::sync::Arc<std::sync::atomic::AtomicBool>)> }

        impl RequestContextHandler {
            // A new profile's folder is made after its context: a page opens only then, at the
            // next draw this asks for (`sync` tries again).
            fn on_request_context_initialized(&self, request_context: Option<&mut RequestContext>) {
                if let (Some((but, done)), Some(context)) = (&self.shuts, request_context) {
                    done.store(shut(context, but), std::sync::atomic::Ordering::Relaxed);
                }
                super::PAINTED.ring();
            }
        }
    }

    /// Our pages' context: WebRTC sends no UDP, Chromium preconnects nowhere, and every connection
    /// (WebRTC's TCP, WebSocket) goes through a proxy that is not there, so it reaches nothing;
    /// loopback too (`<-loopback>`: Chromium otherwise skips the proxy for it). `but`: `https:` on 443,
    /// so a report's public images load, or a desktop's own port (`super::report_loads` refuses the rest). WebRTC's TCP would
    /// pass there too, so a page of ours has no WebRTC (`web_scheme::OURS`).
    /// Whether it took.
    fn shut(context: &RequestContext, but: &str) -> bool {
        let policy = value_create();
        let proxy = value_create();
        let predict = value_create();
        let dead = dictionary_value_create();
        let (Some(policy), Some(proxy), Some(predict), Some(mut dead)) = (policy, proxy, predict, dead) else {
            return false;
        };
        policy.set_string(Some(&"disable_non_proxied_udp".into()));
        // 2: never (a report's `<link rel=preconnect>` and Chromium's own guesses).
        predict.set_int(2);
        dead.set_string(Some(&"mode".into()), Some(&"fixed_servers".into()));
        dead.set_string(Some(&"server".into()), Some(&"127.0.0.1:9".into()));
        dead.set_string(Some(&"bypass_list".into()), Some(&format!("<-loopback>;{but}").as_str().into()));
        proxy.set_dictionary(Some(&mut dead));
        let prefs =
            [("webrtc.ip_handling_policy", policy), ("proxy", proxy), ("net.network_prediction_options", predict)];
        prefs.into_iter().all(|(name, mut value)| {
            // Not empty: the binding passes an empty string as a null `error`, and CEF then sets nothing.
            let mut error = CefString::from(" ");
            context.set_preference(Some(&name.into()), Some(&mut value), Some(&mut error)) == 1
        })
    }

    /// A page of ours as its file was, and where a sheet of ours goes: before a marked report's own.
    struct Bytes {
        own: std::sync::Arc<[u8]>,
        sheet: Option<usize>,
        /// A task's steps (`Page::Steps`): `own` is their file.
        steps: bool,
        /// An app's load in Design (`applet_show`).
        load: Option<u64>,
        /// An app's name for this document, new and unguessable each time it is given other bytes. Only the page made
        /// of these is told it: a line with it is this one's, one of the page before is not. Its first 16 digits are the
        /// host's: those of its opening (`opened_url`).
        doc: String,
    }

    impl Bytes {
        /// A marked report clear and in the theme's colours, an app after its head; any other page as it is.
        fn in_theme(&self, app: bool) -> std::sync::Arc<[u8]> {
            if app {
                return [super::app_head(crate::look::theme(), &self.doc, self.load.is_some()).as_bytes(), &self.own]
                    .concat()
                    .into();
            }
            if self.steps {
                return super::steps_page(crate::look::theme(), &self.own).into_bytes().into();
            }
            let Some(at) = self.sheet else { return self.own.clone() };
            let vars = ottospace_core::routines::report_vars(crate::look::theme());
            let clear = format!("<style>html,body{{background:transparent!important}}{vars}</style>");
            [&self.own[..at], clear.as_bytes(), &self.own[at..]].concat().into()
        }
    }

    /// Whether open page of ours `url` is a task's steps.
    fn is_steps(url: &str) -> bool {
        let served = SERVED.lock().ok();
        served.is_some_and(|served| served.as_ref().and_then(|all| all.get(url)).is_some_and(|page| page.steps))
    }

    /// The bytes of each page of ours open, by its URL (`super::opened_url`), read once as it opens:
    /// a file changed or swapped after is not seen, nor is one gone missed.
    static SERVED: std::sync::Mutex<Option<HashMap<String, Bytes>>> = std::sync::Mutex::new(None);

    wrap_scheme_handler_factory! {
        struct Served;

        impl SchemeHandlerFactory {
            // An `ottospace:` request in our pages' context, on Chromium's IO thread: a page's bytes,
            // or nothing.
            fn create(
                &self,
                browser: Option<&mut Browser>,
                _frame: Option<&mut cef::Frame>,
                _scheme_name: Option<&CefString>,
                request: Option<&mut Request>,
            ) -> Option<ResourceHandler> {
                let url = request.map(|request| CefString::from(&request.url()).to_string())?;
                let own = url.split('#').next().unwrap_or_default();
                let served = SERVED.lock().ok()?;
                let pages = served.as_ref()?;
                if let Some(page) = pages.get(own) {
                    let app = super::is_app(own);
                    let policy = if app || super::is_sealed(own) { super::APP_POLICY } else { CONNECTS_NOWHERE };
                    return Some(Report::new(page.in_theme(app), Default::default(), "text/html", policy, None));
                }
                // An image or video beside an open page: sent to its own host first, then read (plain;
                // an image capped, a video streamed from its file).
                // Beside the page that asks (its main frame's), never another open page's folder.
                let asker = browser.and_then(|browser| browser.main_frame()).map(|frame| CefString::from(&frame.url()).to_string())?;
                let page = pages.get_key_value(asker.split('#').next().unwrap_or_default())?.0;
                let found = super::beside_image(page, own).or_else(|| super::beside_video(page, own));
                let (path, mime) = found.filter(|(path, _)| super::really_beside(page, path))?;
                drop(served);
                if let Some(rest) = own.strip_prefix(super::LOCAL) {
                    let to = format!("{}{rest}", super::IMAGES);
                    return Some(Report::new(std::sync::Arc::from([]), Default::default(), mime, CONNECTS_NOWHERE, Some(to)));
                }
                if mime.starts_with("video/") {
                    return clip(&path, path.clone(), mime);
                }
                let bytes = crate::collect::read_plain(&path, super::MAX_PAGE)?;
                Some(Report::new(bytes.into(), Default::default(), mime, CONNECTS_NOWHERE, None))
            }
        }
    }

    /// A page of ours connects nowhere: no WebSocket, fetch or EventSource, which pass no request
    /// handler of ours.
    const CONNECTS_NOWHERE: &str = "connect-src 'none'";

    wrap_resource_handler! {
        struct Report {
            bytes: std::sync::Arc<[u8]>,
            at: std::sync::Arc<std::sync::atomic::AtomicUsize>,
            mime: &'static str,
            policy: &'static str,
            to: Option<String>,
        }

        impl ResourceHandler {
            fn open(
                &self,
                _request: Option<&mut Request>,
                handle_request: Option<&mut ::std::os::raw::c_int>,
                _callback: Option<&mut Callback>,
            ) -> ::std::os::raw::c_int {
                if let Some(handle) = handle_request {
                    *handle = 1;
                }
                1
            }

            fn response_headers(
                &self,
                response: Option<&mut Response>,
                response_length: Option<&mut i64>,
                redirect_url: Option<&mut CefString>,
            ) {
                // Written through: assigning the wrapper would leave Chromium's string empty.
                if let (Some(to), Some(redirect)) = (&self.to, redirect_url) {
                    redirect.try_set(to);
                }
                if let Some(response) = response {
                    response.set_status(200);
                    response.set_mime_type(Some(&self.mime.into()));
                    response.set_header_by_name(
                        Some(&"Content-Security-Policy".into()),
                        Some(&self.policy.into()),
                        1,
                    );
                }
                if let Some(length) = response_length {
                    *length = self.bytes.len() as i64;
                }
            }

            #[allow(clippy::not_unsafe_ptr_arg_deref)]
            fn read(
                &self,
                data_out: *mut u8,
                bytes_to_read: ::std::os::raw::c_int,
                bytes_read: Option<&mut ::std::os::raw::c_int>,
                _callback: Option<&mut ResourceReadCallback>,
            ) -> ::std::os::raw::c_int {
                let Some(read) = bytes_read else { return 0 };
                let at = self.at.load(std::sync::atomic::Ordering::Relaxed);
                let rest = &self.bytes[at.min(self.bytes.len())..];
                let n = rest.len().min(usize::try_from(bytes_to_read).unwrap_or(0));
                // Safety: Chromium hands `bytes_to_read` bytes at `data_out`.
                unsafe { std::ptr::copy_nonoverlapping(rest.as_ptr(), data_out, n) };
                self.at.store(at + n, std::sync::atomic::Ordering::Relaxed);
                *read = n as ::std::os::raw::c_int;
                (n > 0).into()
            }
        }
    }

    /// The video `file`, asked for as `path`, for a page: made one Chromium plays first if its name
    /// says it may need it (`videos`).
    fn clip(file: &std::path::Path, path: std::path::PathBuf, mime: &'static str) -> Option<ResourceHandler> {
        let (file, len) = crate::collect::open_plain(file)?;
        let video = crate::videos::Video { file: std::sync::Arc::new(file), len, mime };
        Some(Clip::new(path, video, Default::default(), Default::default(), Default::default(), Default::default()))
    }

    // A local page's video, read from its file as played: a seek's Range is a `skip`.
    wrap_resource_handler! {
        struct Clip {
            path: std::path::PathBuf,
            // The file itself, and what is sent, once known.
            own: crate::videos::Video,
            sent: std::sync::Arc<std::sync::OnceLock<crate::videos::Video>>,
            at: std::sync::Arc<std::sync::atomic::AtomicU64>,
            range: std::sync::Arc<std::sync::Mutex<Option<(u64, u64)>>>,
            gone: std::sync::Arc<std::sync::atomic::AtomicBool>,
        }

        impl ResourceHandler {
            // CEF skips to a Range's first byte itself, then asks for headers: the 206 and its
            // Content-Range are ours to say (`libcef/browser/net_service/stream_reader_url_loader.cc`).
            fn open(
                &self,
                request: Option<&mut Request>,
                handle_request: Option<&mut ::std::os::raw::c_int>,
                callback: Option<&mut Callback>,
            ) -> ::std::os::raw::c_int {
                let header = request.map(|request| CefString::from(&request.header_by_name(Some(&"Range".into()))).to_string());
                let (range, sent) = (self.range.clone(), self.sent.clone());
                let send = move |video: crate::videos::Video| {
                    if let (Some(span), Ok(mut kept)) = (header.and_then(|h| super::byte_range(&h, video.len)), range.lock()) {
                        *kept = Some(span);
                    }
                    let _ = sent.set(video);
                };
                let now = !crate::videos::converts(&self.path);
                if let Some(handle) = handle_request {
                    *handle = now.into();
                }
                if now {
                    send(self.own.clone());
                    return 1;
                }
                // Seconds the first time: Chromium goes on when told.
                let Some(callback) = callback.cloned() else { return 0 };
                let (path, own, gone) = (self.path.clone(), self.own.clone(), self.gone.clone());
                let made = std::thread::Builder::new().name("video".into()).spawn(move || {
                    send(crate::videos::playable(&path, own, &gone));
                    callback.cont();
                });
                made.is_ok().into()
            }

            // The page went, or plays from elsewhere: no one waits for it.
            fn cancel(&self) {
                self.gone.store(true, std::sync::atomic::Ordering::Relaxed);
            }

            fn response_headers(
                &self,
                response: Option<&mut Response>,
                response_length: Option<&mut i64>,
                _redirect_url: Option<&mut CefString>,
            ) {
                let Some(video) = self.sent.get() else { return };
                let range = self.range.lock().ok().and_then(|range| *range);
                // CEF skipped for a Range ours did not read (`bytes=<len>-`): nothing satisfies it.
                if range.is_none() && self.at.load(std::sync::atomic::Ordering::Relaxed) > 0 {
                    if let Some(response) = response {
                        response.set_status(416);
                    }
                    if let Some(length) = response_length {
                        *length = 0;
                    }
                    return;
                }
                if let Some(response) = response {
                    response.set_status(if range.is_some() { 206 } else { 200 });
                    response.set_mime_type(Some(&video.mime.into()));
                    response.set_header_by_name(Some(&"Accept-Ranges".into()), Some(&"bytes".into()), 1);
                    if let Some((first, last)) = range {
                        let said = format!("bytes {first}-{last}/{}", video.len);
                        response.set_header_by_name(Some(&"Content-Range".into()), Some(&said.as_str().into()), 1);
                    }
                }
                if let Some(length) = response_length {
                    let sent = range.map_or(video.len, |(first, last)| last + 1 - first);
                    *length = i64::try_from(sent).unwrap_or(i64::MAX);
                }
            }

            fn skip(
                &self,
                bytes_to_skip: i64,
                bytes_skipped: Option<&mut i64>,
                _callback: Option<&mut ResourceSkipCallback>,
            ) -> ::std::os::raw::c_int {
                let (Some(skipped), Some(video)) = (bytes_skipped, self.sent.get()) else { return 0 };
                let at = self.at.load(std::sync::atomic::Ordering::Relaxed);
                // Past the end fails (-2, ERR_FAILED): 0 skipped would mean "later", and hang.
                let Some(n) = u64::try_from(bytes_to_skip).ok().filter(|n| *n > 0 && *n <= video.len.saturating_sub(at)) else {
                    *skipped = -2;
                    return 0;
                };
                self.at.store(at + n, std::sync::atomic::Ordering::Relaxed);
                *skipped = n as i64;
                1
            }

            #[allow(clippy::not_unsafe_ptr_arg_deref)]
            fn read(
                &self,
                data_out: *mut u8,
                bytes_to_read: ::std::os::raw::c_int,
                bytes_read: Option<&mut ::std::os::raw::c_int>,
                _callback: Option<&mut ResourceReadCallback>,
            ) -> ::std::os::raw::c_int {
                use std::os::unix::fs::FileExt;
                let (Some(read), Some(video)) = (bytes_read, self.sent.get()) else { return 0 };
                let at = self.at.load(std::sync::atomic::Ordering::Relaxed);
                // A bounded Range stops at its last byte.
                let end = self.range.lock().ok().and_then(|range| *range).map_or(video.len, |(_, last)| last + 1);
                let want = usize::try_from(bytes_to_read).unwrap_or(0).min(usize::try_from(end.saturating_sub(at)).unwrap_or(usize::MAX));
                // Safety: Chromium hands `bytes_to_read` bytes at `data_out`; `want` is no more.
                let out = unsafe { std::slice::from_raw_parts_mut(data_out, want) };
                // A read that fails (the file cut short under it) fails the request, not a short end.
                let Ok(n) = video.file.read_at(out, at) else {
                    *read = -2;
                    return 0;
                };
                self.at.store(at + n as u64, std::sync::atomic::Ordering::Relaxed);
                *read = n as ::std::os::raw::c_int;
                (n > 0).into()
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
                let frame = self.painter.frame.borrow();
                info.device_scale_factor = frame.scale;
                // The pane is the page's whole screen: a popup is placed inside it.
                let (width, height) = (frame.size.0.max(1), frame.size.1.max(1));
                info.rect = Rect { x: 0, y: 0, width, height };
                info.available_rect = info.rect.clone();
                1
            }

            fn on_popup_show(&self, _browser: Option<&mut Browser>, show: ::std::os::raw::c_int) {
                let mut frame = self.painter.frame.borrow_mut();
                if show == 0 {
                    frame.popup = None;
                } else {
                    frame.popup.get_or_insert_default();
                }
                drop(frame);
                super::PAINTED.ring();
            }

            fn on_popup_size(&self, _browser: Option<&mut Browser>, rect: Option<&Rect>) {
                if let (Some(rect), Some(popup)) = (rect, self.painter.frame.borrow_mut().popup.as_mut()) {
                    popup.0 = rect.clone();
                }
                super::PAINTED.ring();
            }

            // The page starts a drag (a sortable list's row, selected text): the pane's pointer
            // carries it (`Pages::pointer`) until let go, over this page only.
            fn start_dragging(
                &self,
                browser: Option<&mut Browser>,
                drag_data: Option<&mut DragData>,
                allowed_ops: DragOperationsMask,
                x: ::std::os::raw::c_int,
                y: ::std::os::raw::c_int,
            ) -> ::std::os::raw::c_int {
                let (Some(host), Some(source)) = (browser.and_then(|browser| browser.host()), drag_data) else { return 0 };
                // A copy for the page as the drag's target: without the file contents (an image's),
                // which a target is never given.
                let Some(mut data) = ImplDragData::clone(source) else { return 0 };
                data.reset_file_contents();
                let none = DragOperationsMask::from(sys::cef_drag_operations_mask_t::DRAG_OPERATION_NONE);
                let dragging = Dragging { data: Live::new(Clone::clone(&data)), allowed: allowed_ops, now: none, inside: true };
                self.painter.frame.borrow_mut().drag = Some(dragging);
                let event = MouseEvent { x, y, modifiers: sys::cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0 };
                host.drag_target_drag_enter(Some(&mut data), Some(&event), allowed_ops);
                1
            }

            fn update_drag_cursor(&self, _browser: Option<&mut Browser>, operation: DragOperationsMask) {
                if let Some(drag) = self.painter.frame.borrow_mut().drag.as_mut() {
                    drag.now = operation;
                }
            }

            // A GPU frame: Chromium's IOSurface (BGRA), drawn by GPUI's surface as is.
            fn on_accelerated_paint(
                &self,
                browser: Option<&mut Browser>,
                type_: PaintElementType,
                _dirty_rects: Option<&[Rect]>,
                info: Option<&AcceleratedPaintInfo>,
            ) {
                // A popup (a <select>'s list) is a second frame, drawn over the page.
                let Some(info) = info.filter(|info| !info.shared_texture_io_surface.is_null()) else { return };
                let popup = type_ != PaintElementType::default();
                // Or another version loads: the last picture stays (`applet_show`).
                if self.painter.frame.borrow().muted() || self.painter.frame.borrow().held {
                    return;
                }
                if !popup && skip(&self.painter.frame, browser.as_deref(), info) {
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
                // SAFETY: made above, owned here.
                let wrapped = unsafe { CVPixelBuffer::wrap_under_create_rule(buffer) };
                // Chromium reuses its surface once this returns: drawn later, it may hold a newer or
                // older frame (lines jump back and forth). A copy of our own is drawn instead.
                // A popup closed since: nothing to copy. Without a copy (no Metal, a failed blit) Chromium's is drawn.
                if popup && self.painter.frame.borrow().popup.is_none() {
                    return;
                }
                let copy = COPIER.with_borrow_mut(|copier| copier.copy(&wrapped));
                let copied = copy.is_some();
                let buffer = Some(copy.unwrap_or(wrapped));
                let mut frame = self.painter.frame.borrow_mut();
                match (popup, frame.popup.as_mut()) {
                    (false, _) => {
                        (frame.surface, frame.painted) = (buffer, Some(std::time::Instant::now()));
                        frame.copied = copied;
                        // Of an older size (asked again below), it is as the one before it.
                        if frame.fits() || frame.painted_scale == 0. {
                            frame.painted_scale = frame.scale;
                        }
                        crate::freeze::stamp(&crate::freeze::PAGE_PAINT);
                    }
                    (true, Some(shown)) => shown.1 = buffer,
                    (true, None) => return,
                }
                frame.seq += 1;
                // Stale (a size or scale change Chromium dropped mid-frame, e.g. 2x to 1x): ask again,
                // or nothing repaints it.
                let stale = !popup && frame.laid && !frame.fits();
                let host = browser.filter(|_| stale).and_then(|browser| browser.host());
                if frame.chat {
                    let seq = frame.seq;
                    crate::chat_trace::mark("cef_paint", || serde_json::json!({ "seq": seq }));
                    // A paint may have more behind it (a rAF, an image decoded): two more frames.
                    frame.train = frame.train.max(2);
                    // Owed (stale, or shown past `SKIPS`): begin frames go on (`pace`, on show only)
                    // until its whole picture paints.
                    (frame.waiting, frame.asks) = if frame.owed() { (Some(Waited::now()), frame.asks) } else { (None, 0) };
                    // The next as soon as this one is done, a refresh after it began at the soonest: a
                    // frame slower than a refresh (a long page scrolled) is not left a refresh idle.
                    let wait = hold(frame.begun, REFRESH);
                    drop(frame);
                    pace_at(wait);
                    if let Some(host) = &host {
                        resync(host);
                    }
                    return super::PAINTED.ring();
                }
                let behind = frame.behind;
                drop(frame);
                if let Some(host) = &host {
                    resync(host);
                }
                if !behind {
                    super::PAINTED.ring();
                }
            }
        }
    }

    /// Whether this paint is the page's new size fitted inside its old one, black at the sides: not
    /// shown, the last picture stays and Chromium is asked again. Past `SKIPS` in a row it is shown:
    /// a page is never left on an old picture.
    fn skip(frame: &RefCell<Frame>, browser: Option<&Browser>, info: &AcceleratedPaintInfo) -> bool {
        let (all, page) = (&info.extra.visible_rect, &info.extra.content_rect);
        let fitted = page.width < all.width || page.height < all.height;
        let mut frame = frame.borrow_mut();
        frame.skipped = if fitted { frame.skipped.saturating_add(1) } else { 0 };
        if !fitted || frame.skipped > SKIPS {
            return false;
        }
        crate::freeze::stamp(&crate::freeze::PAGE_PAINT);
        let wait = frame.chat.then(|| {
            (frame.train, frame.waiting) = (frame.train.max(2), Some(Waited::now()));
            hold(frame.begun, REFRESH)
        });
        drop(frame);
        if let Some(wait) = wait {
            pace_at(wait);
        }
        if let Some(host) = browser.and_then(|browser| browser.host()) {
            resync(&host);
            // Its size may be as it was: a resync alone then paints nothing.
            host.invalidate(PaintElementType::default());
        }
        true
    }

    /// Copies Chromium's frames on the GPU into buffers of our own (a pool per size: the page's, a popup's).
    #[derive(Default)]
    struct Copier {
        /// Made once: none without Metal.
        gpu: Option<Option<(metal::CommandQueue, core_video::metal_texture_cache::CVMetalTextureCache)>>,
        /// The last used first; two kept.
        pools: Vec<((usize, usize), core_video::pixel_buffer_pool::CVPixelBufferPool)>,
        /// The last copies handed out: a window frame still drawing one keeps it out of its pool.
        recent: std::collections::VecDeque<CVPixelBuffer>,
    }

    impl Copier {
        /// `from`'s pixels in a buffer of ours, the GPU done with them; none without Metal or on a failed blit.
        fn copy(&mut self, from: &CVPixelBuffer) -> Option<CVPixelBuffer> {
            use core_foundation::{boolean::CFBoolean, dictionary::CFDictionary, number::CFNumber, string::CFString};
            use core_video::pixel_buffer::{CVPixelBufferKeys, kCVPixelFormatType_32BGRA};
            use std::mem::ManuallyDrop;
            let gpu = self.gpu.get_or_insert_with(|| {
                let device = metal::Device::system_default()?;
                let cache =
                    core_video::metal_texture_cache::CVMetalTextureCache::new(None, device.clone(), None).ok()?;
                Some((device.new_command_queue(), cache))
            });
            let (queue, cache) = gpu.as_ref()?;
            let size = (from.get_width(), from.get_height());
            match self.pools.iter().position(|(at, _)| *at == size) {
                Some(n) => {
                    let pool = self.pools.remove(n);
                    self.pools.insert(0, pool);
                }
                None => {
                    let key = |k: CVPixelBufferKeys| CFString::from(k);
                    let attributes = CFDictionary::from_CFType_pairs(&[
                        (
                            key(CVPixelBufferKeys::PixelFormatType),
                            CFNumber::from(kCVPixelFormatType_32BGRA as i64).as_CFType(),
                        ),
                        (key(CVPixelBufferKeys::Width), CFNumber::from(size.0 as i64).as_CFType()),
                        (key(CVPixelBufferKeys::Height), CFNumber::from(size.1 as i64).as_CFType()),
                        (
                            key(CVPixelBufferKeys::IOSurfaceProperties),
                            CFDictionary::<CFString, CFString>::from_CFType_pairs(&[]).as_CFType(),
                        ),
                        (key(CVPixelBufferKeys::MetalCompatibility), CFBoolean::true_value().as_CFType()),
                    ]);
                    let pool = core_video::pixel_buffer_pool::CVPixelBufferPool::new(None, Some(&attributes)).ok()?;
                    self.pools.truncate(1);
                    self.pools.insert(0, (size, pool));
                }
            }
            let to = self.pools[0].1.create_pixel_buffer().ok()?;
            let texture = |buffer: &CVPixelBuffer| {
                let format = metal::MTLPixelFormat::BGRA8Unorm;
                cache.create_texture_from_image(buffer.as_concrete_TypeRef(), None, format, size.0, size.1, 0).ok()
            };
            let (source, target) = (texture(from)?, texture(&to)?);
            // `get_texture` wraps the cache's texture without retaining it: never released here.
            let (from_gpu, to_gpu) =
                (source.get_texture().map(ManuallyDrop::new)?, target.get_texture().map(ManuallyDrop::new)?);
            let commands = queue.new_command_buffer();
            let blit = commands.new_blit_command_encoder();
            let whole = metal::MTLSize { width: size.0 as u64, height: size.1 as u64, depth: 1 };
            let origin = metal::MTLOrigin { x: 0, y: 0, z: 0 };
            blit.copy_from_texture(&from_gpu, 0, 0, origin, whole, &to_gpu, 0, 0, origin);
            blit.end_encoding();
            commands.commit();
            // Before Chromium takes its surface back, as this callback returns; the cache lets go of it too.
            commands.wait_until_completed();
            let done = commands.status() == metal::MTLCommandBufferStatus::Completed;
            drop((source, target));
            cache.flush(0);
            if !done {
                return None;
            }
            // GPUI may still draw the last few (its frames in flight): held, they stay out of the pool.
            if self.recent.len() == 4 {
                self.recent.pop_front();
            }
            self.recent.push_back(to.clone());
            Some(to)
        }
    }

    thread_local! {
        /// Chromium's frames copied into buffers of our own (`on_accelerated_paint`).
        static COPIER: RefCell<Copier> = RefCell::new(Copier::default());
        /// The window's scale, as a page last drew: a new page's first paint is at it, not a 2x
        /// one repainted at 1x (a 1x display's).
        static SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(2.) };
        /// Every browser made and not yet closed, popups too: a quit closes them and waits.
        static BROWSERS: RefCell<Vec<Browser>> = const { RefCell::new(Vec::new()) };
        /// A quit is held until then, or until every browser closed (`quitting`).
        static QUIT: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
        /// Inside `do_message_loop_work`, from the timer.
        static PUMPING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        /// ottospace's own quit, done before Chromium's shutdown (`before_shutdown`).
        static BEFORE_SHUTDOWN: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
        /// Chromium has shut down: a release of one of its objects would reach freed state.
        static SHUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        /// The DevTools panes' bridge (`devtools_bridge`), started at the first pane's.
        static BRIDGE: RefCell<Option<crate::devtools_bridge::Bridge>> = const { RefCell::new(None) };
        /// A DevTools page's message ids as sent to the page it inspects, each to its link, its
        /// connection and its own id: a page's DevTools number one sequence for every sender (agent
        /// mode's asks too).
        static RELAYED: RefCell<HashMap<i64, (crate::devtools_bridge::Link, u64, String)>> = RefCell::new(HashMap::new());
    }

    /// One of Chromium's objects, let go only while Chromium runs: GPUI drops the workspace (its
    /// pages, a canvas's host) after the quit's `shutdown`, and those are then kept to the exit.
    struct Live<T>(std::mem::ManuallyDrop<T>);

    impl<T> Live<T> {
        fn new(value: T) -> Self {
            Self(std::mem::ManuallyDrop::new(value))
        }
    }

    impl<T> std::ops::Deref for Live<T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.0
        }
    }

    impl<T> Drop for Live<T> {
        fn drop(&mut self) {
            if !SHUT.get() {
                // SAFETY: dropped once, here.
                unsafe { std::mem::ManuallyDrop::drop(&mut self.0) }
            }
        }
    }

    wrap_life_span_handler! {
        struct Lives { host: Host, tools: bool, local: bool, app: bool }

        impl LifeSpanHandler {
            // A page's new window (`target=_blank`, `window.open`) opens in its pane instead: a
            // popup would be a window of Chromium's own, outside ottospace. Only a web page, and not
            // one for the background (⌘-click): a blank or script target would wipe the page.
            fn on_before_popup(
                &self,
                browser: Option<&mut Browser>,
                _frame: Option<&mut cef::Frame>,
                _popup_id: ::std::os::raw::c_int,
                target_url: Option<&CefString>,
                _target_frame_name: Option<&CefString>,
                target_disposition: WindowOpenDisposition,
                user_gesture: ::std::os::raw::c_int,
                _popup_features: Option<&PopupFeatures>,
                _window_info: Option<&mut WindowInfo>,
                _client: Option<&mut Option<Client>>,
                _settings: Option<&mut BrowserSettings>,
                _extra_info: Option<&mut Option<DictionaryValue>>,
                _no_javascript_access: Option<&mut ::std::os::raw::c_int>,
            ) -> ::std::os::raw::c_int {
                // DevTools' own links (a source's site) open nothing, nor an app's or a desktop's: it has no way out.
                if self.tools || self.app {
                    return 1;
                }
                let url = target_url.map(|url| url.to_string()).unwrap_or_default();
                let web = ["http://", "https://"].iter().any(|scheme| url.get(..scheme.len()).is_some_and(|s| s.eq_ignore_ascii_case(scheme)));
                // A page of ours loads nothing more: its links open in the browser, on a click only
                // (a script's `window.open` carries nothing out).
                if self.local {
                    if web && user_gesture != 0 {
                        drop(ottospace_mac::meeting::open_url(&url));
                    }
                    return 1;
                }
                let background = *target_disposition.as_ref() == sys::cef_window_open_disposition_t::CEF_WOD_NEW_BACKGROUND_TAB;
                if web && !background && let Some(frame) = browser.and_then(|browser| browser.main_frame()) {
                    frame.load_url(Some(&url.as_str().into()));
                }
                1
            }

            fn on_after_created(&self, browser: Option<&mut Browser>) {
                if let Some(browser) = browser {
                    BROWSERS.with_borrow_mut(|all| all.push(browser.clone()));
                }
            }

            fn on_before_close(&self, browser: Option<&mut Browser>) {
                if let Some(id) = browser.map(|browser| browser.identifier()) {
                    BROWSERS.with_borrow_mut(|all| all.retain(|browser| browser.identifier() != id));
                }
            }
        }
    }

    /// What the conversation page writes before each message to the app (`chat_page`).
    const POSTED: &str = "ottospace-chat:";

    /// And what an app's page writes before each ask (`otto.js`).
    const ASKED_OF_US: &str = "ottospace-applet:";

    wrap_display_handler! {
        struct Shapes { painter: Painter, chat: bool, app: bool }

        impl DisplayHandler {
            // The page went somewhere (a link, its history): its main frame's address, for the
            // pane's header and the core (`Action::WebAt`).
            fn on_address_change(
                &self,
                _browser: Option<&mut Browser>,
                frame: Option<&mut cef::Frame>,
                url: Option<&CefString>,
            ) {
                if let (Some(frame), Some(url)) = (frame, url)
                    && frame.is_main() != 0
                {
                    let url = url.to_string();
                    let mut painted = self.painter.frame.borrow_mut();
                    let web = url.starts_with("https://") || url.starts_with("http://");
                    painted.web_since = web.then_some(painted.seq);
                    painted.went = Some(url);
                    if std::mem::take(&mut painted.loads) {
                        painted.turned();
                    }
                    drop(painted);
                    super::PAINTED.ring();
                }
            }

            // An app's asks, and the conversation page's messages, its console lines with our mark: from that page
            // alone, never a web pane's (`chat` is false there). The conversation's other lines are left to log.
            fn on_console_message(
                &self,
                _browser: Option<&mut Browser>,
                _level: LogSeverity,
                message: Option<&CefString>,
                _source: Option<&CefString>,
                _line: ::std::os::raw::c_int,
            ) -> ::std::os::raw::c_int {
                let Some(message) = message.map(|m| m.to_string()).filter(|_| self.chat || self.app) else { return 0 };
                if self.app {
                    // Its other lines go nowhere: they may hold the user's data.
                    if let Some(ask) = message.strip_prefix(ASKED_OF_US) {
                        let mut frame = self.painter.frame.borrow_mut();
                        if frame.posted.len() < 256 {
                            frame.posted.push((ask.to_string(), std::time::Instant::now()));
                        }
                        drop(frame);
                        super::PAINTED.ring();
                    }
                    return 1;
                }
                if let Some(traced) = message.strip_prefix("ottospace-trace:") {
                    crate::chat_trace::page(traced);
                    return 1;
                }
                if message == ALIVE {
                    let mut frame = self.painter.frame.borrow_mut();
                    frame.alive = Some(frame.asks);
                    return 1;
                }
                let Some(message) = message.strip_prefix(POSTED) else { return 0 };
                crate::chat_trace::mark("console_in", || {
                    serde_json::json!({ "head": message.chars().take(16).collect::<String>() })
                });
                let mut frame = self.painter.frame.borrow_mut();
                // A page that never stops posting cannot grow this without end.
                if frame.posted.len() < 256 {
                    frame.posted.push((message.to_string(), std::time::Instant::now()));
                }
                drop(frame);
                super::PAINTED.ring();
                1
            }

            // The page's pointer shape, drawn by the pane (GPUI sets the pointer over it).
            fn on_cursor_change(
                &self,
                _browser: Option<&mut Browser>,
                _cursor: *mut u8,
                type_: CursorType,
                _custom_cursor_info: Option<&CursorInfo>,
            ) -> ::std::os::raw::c_int {
                let style = cursor_style(*type_.as_ref());
                let changed = std::mem::replace(&mut self.painter.frame.borrow_mut().cursor, style) != style;
                if changed {
                    super::PAINTED.ring();
                }
                1
            }
        }
    }

    wrap_context_menu_handler! {
        struct Menus { painter: Painter }

        impl ContextMenuHandler {
            // A right-click's menu: the page's entries (Back, Reload, Copy, Inspect…) in AppKit's
            // menu, the one chosen handed back. A test run shows none: AppKit's menu would take the
            // keyboard and wait for the user's hand. Nor does a task's right-click, for the same reason.
            fn run_context_menu(
                &self,
                browser: Option<&mut Browser>,
                _frame: Option<&mut cef::Frame>,
                params: Option<&mut ContextMenuParams>,
                model: Option<&mut MenuModel>,
                callback: Option<&mut RunContextMenuCallback>,
            ) -> ::std::os::raw::c_int {
                let (Some(params), Some(model), Some(callback)) = (params, model, callback) else { return 0 };
                // The frame is let go first: cancelling may come back to it.
                let place = (params.xcoord().into(), params.ycoord().into());
                let refused = self.painter.frame.borrow_mut().presses.refuses(place);
                if refused {
                    callback.cancel();
                    return 1;
                }
                let (origin, view) = {
                    let frame = self.painter.frame.borrow();
                    (frame.origin, frame.view)
                };
                // Not while quitting: its window may be gone.
                if view.is_null() || QUIT.get().is_some() || std::env::var_os("OTTOSPACE_E2E").is_some() {
                    super::MENUS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    callback.cancel();
                    return 1;
                }
                use ottospace_mac::context_menu::{Entry, pop_up, right_button_down};
                use sys::cef_menu_item_type_t as T;
                let view_source = sys::cef_menu_id_t::MENU_ID_VIEW_SOURCE as i32;
                let mut entries: Vec<Entry> = (0..model.count())
                    .filter_map(|i| match *model.type_at(i).as_ref() {
                        T::MENUITEMTYPE_SEPARATOR => Some(Entry::Separator),
                        // A submenu (spelling's) is left out, and View Page Source: its popup
                        // would be refused (`on_before_popup`).
                        T::MENUITEMTYPE_SUBMENU => None,
                        _ if model.command_id_at(i) == view_source => None,
                        _ => Some(Entry::Item {
                            id: model.command_id_at(i),
                            // `&` marks a mnemonic on Windows; `&&` is one.
                            title: CefString::from(&model.label_at(i)).to_string().replace("&&", "\u{0}").replace('&', "").replace('\u{0}', "&"),
                            enabled: model.is_enabled_at(i) != 0,
                            checked: model.is_checked_at(i) != 0,
                        }),
                    })
                    .collect();
                // No separator first, last or twice.
                entries.dedup_by(|a, b| matches!((a, b), (Entry::Separator, Entry::Separator)));
                while matches!(entries.last(), Some(Entry::Separator)) {
                    entries.pop();
                }
                if matches!(entries.first(), Some(Entry::Separator)) {
                    entries.remove(0);
                }
                // The button's release, if not already sent: the menu takes it.
                let held = right_button_down();
                let (x, y) = (f32::from(origin.x) + params.xcoord() as f32, f32::from(origin.y) + params.ycoord() as f32);
                // SAFETY: the view of the window that drew the pane last, not quitting; outside GPUI's updates.
                let chosen = unsafe { pop_up(view, x.into(), y.into(), &entries) };
                // The menu took the button's release: the page gets it.
                if held && let Some(host) = browser.and_then(|browser| browser.host()) {
                    let event = MouseEvent { x: params.xcoord(), y: params.ycoord(), modifiers: 0 };
                    host.send_mouse_click_event(Some(&event), MouseButtonType::from(sys::cef_mouse_button_type_t::MBT_RIGHT), 1, 1);
                }
                match chosen {
                    Some(id) => callback.cont(id, EventFlags::default()),
                    None => callback.cancel(),
                }
                1
            }
        }
    }

    /// GPUI's pointer for Chromium's; a shape it has none of (a custom image) is the arrow, and
    /// so is none: GPUI hides the pointer until it moves, and a page asking for it back could not.
    fn cursor_style(kind: sys::cef_cursor_type_t) -> gpui::CursorStyle {
        use gpui::CursorStyle as C;
        use sys::cef_cursor_type_t as T;
        match kind {
            T::CT_CROSS => C::Crosshair,
            T::CT_HAND => C::PointingHand,
            T::CT_IBEAM => C::IBeam,
            T::CT_VERTICALTEXT => C::IBeamCursorForVerticalLayout,
            T::CT_EASTWESTRESIZE => C::ResizeLeftRight,
            T::CT_NORTHSOUTHRESIZE => C::ResizeUpDown,
            T::CT_EASTRESIZE => C::ResizeRight,
            T::CT_WESTRESIZE => C::ResizeLeft,
            T::CT_NORTHRESIZE => C::ResizeUp,
            T::CT_SOUTHRESIZE => C::ResizeDown,
            T::CT_NORTHWESTSOUTHEASTRESIZE | T::CT_NORTHWESTRESIZE | T::CT_SOUTHEASTRESIZE => C::ResizeUpLeftDownRight,
            T::CT_NORTHEASTSOUTHWESTRESIZE | T::CT_NORTHEASTRESIZE | T::CT_SOUTHWESTRESIZE => C::ResizeUpRightDownLeft,
            T::CT_NODROP | T::CT_DND_NONE => C::OperationNotAllowed,
            T::CT_DND_COPY => C::DragCopy,
            T::CT_DND_LINK => C::DragLink,
            T::CT_COLUMNRESIZE => C::ResizeColumn,
            T::CT_ROWRESIZE => C::ResizeRow,
            T::CT_NOTALLOWED => C::OperationNotAllowed,
            T::CT_GRAB => C::OpenHand,
            T::CT_GRABBING => C::ClosedHand,
            T::CT_ALIAS => C::DragLink,
            T::CT_COPY => C::DragCopy,
            T::CT_CONTEXTMENU => C::ContextualMenu,
            _ => C::Arrow,
        }
    }

    thread_local! {
        /// The DevTools answers awaited, by message id: each to its asker.
        static ASKED: RefCell<HashMap<i32, std::sync::mpsc::Sender<Result<Vec<u8>, Vec<u8>>>>> = RefCell::new(HashMap::new());
        /// The DevTools events heard for a `web_console` or `web_eval`, by browser: from `listen` to `heard`.
        static HEARD: RefCell<HashMap<i32, (super::Hear, Vec<(String, serde_json::Value)>)>> = RefCell::new(HashMap::new());
        /// The requests of each page a task holds, by browser (`Pages::records`), and whether its
        /// page's DevTools were open last frame: closing them turns `Network` off, so it is turned on again.
        static NET: RefCell<HashMap<i32, (ottospace_core::ax_web::Net, bool, bool)>> = RefCell::new(HashMap::new());
    }

    /// A response to a held page from past its reach (a name looked up public, then answering from
    /// the local network: rebinding): the page is left for a blank one, its held steps dropped, and a
    /// read says why. A page the user went to is never checked (`Guard::own`).
    fn came(browser: &mut Browser, frame: &std::rc::Weak<RefCell<Frame>>, params: &serde_json::Value) {
        let Some(frame) = frame.upgrade() else { return };
        let response = |key: &str| params.pointer(&format!("/response/{key}")).cloned().unwrap_or_default();
        let (ip, port, url) = (response("remoteIPAddress"), response("remotePort"), response("url"));
        let Ok(mut frame) = frame.try_borrow_mut() else { return };
        let guard = &mut frame.guard;
        let Some(reach) = guard.reach.filter(|_| !guard.users_page()) else { return };
        let to = (ip.as_str(), port.as_u64(), url.as_str().unwrap_or_default());
        let Err(why) = ottospace_core::ax_web::came_from(to, reach) else { return };
        (guard.refused, guard.left) = (Some(why), Some(why));
        guard.held.clear();
        guard.cleared = None;
        drop(frame);
        if let Some(main) = browser.main_frame() {
            main.load_url(Some(&"about:blank".into()));
        }
    }

    /// The next DevTools message's id.
    static ASK: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

    wrap_dev_tools_message_observer! {
        struct Answers { host: Host, frame: std::rc::Weak<RefCell<Frame>> }

        impl DevToolsMessageObserver {
            fn on_dev_tools_method_result(
                &self,
                _browser: Option<&mut Browser>,
                message_id: ::std::os::raw::c_int,
                success: ::std::os::raw::c_int,
                result: Option<&[u8]>,
            ) {
                if let Some(asker) = ASKED.with_borrow_mut(|asked| asked.remove(&message_id)) {
                    let result = result.unwrap_or_default().to_vec();
                    let _ = asker.send(if success != 0 { Ok(result) } else { Err(result) });
                }
            }

            // Kept only while a read listens to this page.
            fn on_dev_tools_event(&self, browser: Option<&mut Browser>, method: Option<&CefString>, params: Option<&[u8]>) {
                let Some(browser) = browser else { return };
                let id = browser.identifier();
                let method = method.map(|method| method.to_string()).unwrap_or_default();
                if matches!(method.as_str(), "Page.frameNavigated" | "Page.frameDetached") {
                    let params = params.and_then(|params| serde_json::from_slice(params).ok()).unwrap_or_default();
                    NET.with_borrow_mut(|net| {
                        match net.get_mut(&id) {
                            Some((net, ..)) if method == "Page.frameNavigated" => net.navigated(&params),
                            Some((net, ..)) => net.detached(&params),
                            None => {}
                        }
                    });
                    return;
                }
                if method.starts_with("Network.") {
                    if !ottospace_core::ax_web::Net::EVENTS.contains(&method.as_str()) {
                        return;
                    }
                    let params = params.and_then(|params| serde_json::from_slice(params).ok()).unwrap_or_default();
                    if method == "Network.responseReceived" {
                        came(browser, &self.frame, &params);
                    }
                    NET.with_borrow_mut(|net| {
                        let Some((net, _, true)) = net.get_mut(&id) else { return };
                        net.heard(&method, &params);
                    });
                    return;
                }
                let Some(hear) = HEARD.with_borrow(|heard| heard.get(&id).map(|(hear, _)| *hear)) else { return };
                if (hear == super::Hear::Contexts) != (method == "Runtime.executionContextCreated") {
                    return;
                }
                let params = params.and_then(|params| serde_json::from_slice(params).ok()).unwrap_or_default();
                // Only an error or warning of the console's is kept; a page logging without end keeps its last ones.
                let event = (method, params);
                let console = hear == super::Hear::Console;
                if console && ottospace_core::ax_web::console(std::slice::from_ref(&event)).is_empty() {
                    return;
                }
                HEARD.with_borrow_mut(|heard| {
                    let Some((_, events)) = heard.get_mut(&id) else { return };
                    if events.len() >= 1000 {
                        events.remove(0);
                    }
                    events.push(event);
                });
            }
        }
    }

    /// The first id a DevTools page's message is sent as: far above agent mode's (`ASK`).
    static RELAY_ID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1 << 30);

    /// What a DevTools page may have left on in the page's one DevTools session: a paused script,
    /// paused new frames and workers, the element picker, throttling, blocking, a device's size.
    /// Sent as its pane closes and as it connects again (reloaded: its `enable`s must count again).
    /// Agent mode's asks need none of it on.
    const LEFT_ON: [(&str, &str); 16] = [
        ("Debugger.disable", "{}"),
        ("Target.setAutoAttach", r#"{"autoAttach":false,"waitForDebuggerOnStart":false,"flatten":true}"#),
        ("Overlay.setInspectMode", r#"{"mode":"none","highlightConfig":{}}"#),
        ("Overlay.hideHighlight", "{}"),
        ("Overlay.disable", "{}"),
        ("Network.setCacheDisabled", r#"{"cacheDisabled":false}"#),
        ("Network.setBlockedURLs", r#"{"urls":[]}"#),
        (
            "Network.emulateNetworkConditions",
            r#"{"offline":false,"latency":0,"downloadThroughput":-1,"uploadThroughput":-1}"#,
        ),
        ("Fetch.disable", "{}"),
        ("Emulation.clearDeviceMetricsOverride", "{}"),
        ("Emulation.setCPUThrottlingRate", r#"{"rate":1}"#),
        ("CSS.disable", "{}"),
        ("DOM.disable", "{}"),
        ("Runtime.disable", "{}"),
        ("Log.disable", "{}"),
        // On again for a page a task holds (`Pages::records`).
        ("Network.disable", "{}"),
    ];

    /// `LEFT_ON` to the page `host` holds.
    fn left_off(host: &BrowserHost) {
        for (method, params) in LEFT_ON {
            let id = RELAY_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let message = format!(r#"{{"id":{id},"method":"{method}","params":{params}}}"#);
            host.send_dev_tools_message(Some(message.as_bytes()));
        }
    }

    wrap_dev_tools_message_observer! {
        struct Relay { link: crate::devtools_bridge::Link }

        impl DevToolsMessageObserver {
            // The page's every DevTools message: its events and this link's answers, to its DevTools.
            fn on_dev_tools_message(&self, _browser: Option<&mut Browser>, message: Option<&[u8]>) -> ::std::os::raw::c_int {
                let Some(mut text) = message.and_then(|m| std::str::from_utf8(m).ok()).map(str::to_string) else {
                    return 0;
                };
                let mut to = None;
                if let Some((at, id)) = crate::devtools_bridge::top_id(&text) {
                    let own = RELAYED.with_borrow_mut(|relayed| match relayed.get(&id) {
                        Some((link, ..)) if *link == self.link => relayed.remove(&id),
                        _ => None,
                    });
                    // Another sender's answer.
                    let Some((_, number, own)) = own else { return 0 };
                    text.replace_range(at, &own);
                    to = Some(number);
                }
                bridge(false, |bridge| bridge.send(self.link, to, text));
                1
            }
        }
    }

    /// `f` on the bridge; `start`: started if it is not (it may have failed before).
    fn bridge<T>(start: bool, f: impl FnOnce(&crate::devtools_bridge::Bridge) -> T) -> Option<T> {
        BRIDGE.with_borrow_mut(|bridge| {
            if start && bridge.is_none() {
                *bridge = crate::devtools_bridge::Bridge::start(|| super::PAINTED.ring());
            }
            bridge.as_ref().map(f)
        })
    }

    wrap_keyboard_handler! {
        struct Keys { host: Host }

        impl KeyboardHandler {
            // A key the page left alone ends here. Chromium would hand it to the app's menu
            // (`performKeyEquivalent:`), where a plain E matched Edit's Emoji & Symbols (fn E) and
            // opened the palette. The window's own keys were matched before the page had it.
            fn on_key_event(&self, _browser: Option<&mut Browser>, _event: Option<&KeyEvent>, _os_event: *mut u8) -> ::std::os::raw::c_int {
                1
            }
        }
    }

    /// What a report may load from the network: images, fonts, stylesheets and media.
    const REPORT_PARTS: [ResourceType; 4] =
        [ResourceType::IMAGE, ResourceType::FONT_RESOURCE, ResourceType::STYLESHEET, ResourceType::MEDIA];

    wrap_resource_request_handler! {
        struct Shut { allowed: String, report: bool, images: bool, desk: bool }

        impl ResourceRequestHandler {
            // A page of ours: every request but its own file and `data:` refused, on Chromium's IO thread;
            // a report's also loads its parts (`REPORT_PARTS`) over `https:` from public hosts
            // (`super::report_loads`). A redirect's target comes here again.
            fn on_before_resource_load(
                &self,
                _browser: Option<&mut Browser>,
                _frame: Option<&mut cef::Frame>,
                request: Option<&mut Request>,
                _callback: Option<&mut Callback>,
            ) -> ReturnValue {
                let Some(request) = request else { return ReturnValue::CANCEL };
                let url = CefString::from(&request.url()).to_string();
                let allows = if self.desk {
                    super::desk_allows(&self.allowed, &url)
                } else if self.report {
                    let image = self.images && request.resource_type() == ResourceType::IMAGE;
                    let video = self.images && request.resource_type() == ResourceType::MEDIA;
                    super::report_loads(&self.allowed, &url, REPORT_PARTS.contains(&request.resource_type()))
                        || image && super::beside_image(&self.allowed, &url).is_some()
                        || video && super::beside_video(&self.allowed, &url).is_some()
                } else {
                    super::local_allows(&self.allowed, &url)
                };
                if allows { ReturnValue::CONTINUE } else { ReturnValue::CANCEL }
            }
        }
    }

    /// `painter`'s renderer ended: kept as its page's stop, and logged as `page`'s.
    fn ended(painter: &Painter, page: &str, status: TerminationStatus, code: i32) {
        let stop = PageStop { end: renderer_end(status, code) };
        painter.frame.borrow_mut().stopped = Some(stop);
        // Names and numbers only: never the page's address or content.
        let fields = serde_json::json!({ "page": page, "stop": stop.kind(), "end": stop.end });
        crate::event_log::event("page_stopped", fields);
        // No paint follows: the workspace draws the stop now.
        super::PAINTED.ring();
    }

    wrap_request_handler! {
        struct Local { allowed: String, report: bool, images: bool, desk: bool, painter: Painter }

        impl RequestHandler {
            // Its renderer ended: also the helper's own exit when it could not confirm WebRTC gone
            // (`bin/web_helper.rs`, `WEBRTC_EXIT`). The page says why from then on, never shown again.
            fn on_render_process_terminated(
                &self,
                _browser: Option<&mut Browser>,
                status: TerminationStatus,
                error_code: ::std::os::raw::c_int,
                _error_string: Option<&CefString>,
            ) {
                let page = match self.report {
                    _ if super::is_app(&self.allowed) => "app",
                    _ if super::is_sealed(&self.allowed) => "sealed",
                    _ if self.desk => "desktop",
                    true => "report",
                    false => "conversation",
                };
                ended(&self.painter, page, status, error_code);
            }

            // A link the user followed out of a page of ours opens in the browser; the page stays.
            fn on_before_browse(
                &self,
                _browser: Option<&mut Browser>,
                frame: Option<&mut cef::Frame>,
                request: Option<&mut Request>,
                user_gesture: ::std::os::raw::c_int,
                _is_redirect: ::std::os::raw::c_int,
            ) -> ::std::os::raw::c_int {
                let main = frame.is_none_or(|frame| frame.is_main() != 0);
                let url = request.map(|request| CefString::from(&request.url()).to_string()).unwrap_or_default();
                // A desktop's page goes nowhere else, and opens nothing on this Mac.
                if self.desk {
                    return (!super::desk_allows(&self.allowed, &url)).into();
                }
                if super::local_allows(&self.allowed, &url) {
                    // Loaded anew: a click in the one before is not for it.
                    if main {
                        let mut frame = self.painter.frame.borrow_mut();
                        frame.loads = true;
                        frame.turned();
                    }
                    return 0;
                }
                let web = ["http://", "https://"].iter().any(|scheme| url.get(..scheme.len()).is_some_and(|s| s.eq_ignore_ascii_case(scheme)));
                // Never an app's: a link would carry out what it keeps. Nor a machine's page's.
                if web && user_gesture != 0 && !super::is_app(&self.allowed) && !super::is_sealed(&self.allowed) {
                    drop(ottospace_mac::meeting::open_url(&url));
                }
                1
            }

            fn resource_request_handler(
                &self,
                _browser: Option<&mut Browser>,
                _frame: Option<&mut cef::Frame>,
                _request: Option<&mut Request>,
                _is_navigation: ::std::os::raw::c_int,
                _is_download: ::std::os::raw::c_int,
                _request_initiator: Option<&CefString>,
                _disable_default_handling: Option<&mut ::std::os::raw::c_int>,
            ) -> Option<ResourceRequestHandler> {
                Some(Shut::new(self.allowed.clone(), self.report, self.images, self.desk))
            }
        }
    }

    /// The address `browser`'s main frame shows, on any thread; none: empty.
    fn main_url(browser: Option<&mut Browser>) -> String {
        let main = browser.and_then(|browser| browser.main_frame());
        main.map(|main| CefString::from(&main.url()).to_string()).unwrap_or_default()
    }

    /// Frames' lookups under way, over every page, and the most at once: past it, a frame's request is refused.
    static LOOKING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    const LOOKING_MOST: usize = 32;

    wrap_resource_request_handler! {
        struct Framed { checked: Shared }

        impl ResourceRequestHandler {
            // A frame's navigation in a page a task holds, on Chromium's IO thread, a redirect's target too:
            // sent once its name's answers pass at the page's reach. Held, never stopped and loaded again as
            // the page's own step is: `load_url` in a frame has Chromium kill the page (bad IPC message,
            // reason 213: CEF names the address's origin as the asker), or is lost if the frame never loaded.
            fn on_before_resource_load(
                &self,
                browser: Option<&mut Browser>,
                _frame: Option<&mut cef::Frame>,
                request: Option<&mut Request>,
                callback: Option<&mut Callback>,
            ) -> ReturnValue {
                use ottospace_core::ax_web::{Hop, agent_resolved, frame_hop};
                use std::sync::atomic::Ordering::Relaxed;
                let (Some(request), Some(callback)) = (request, callback) else { return ReturnValue::CANCEL };
                if super::file_sealed(&CefString::from(&request.url()).to_string()) {
                    return ReturnValue::CANCEL;
                }
                let Some(asked) = Checked::of(&self.checked).reach else { return ReturnValue::CONTINUE };
                let host = match frame_hop(&CefString::from(&request.url()).to_string(), &main_url(browser), asked) {
                    Hop::Go => return ReturnValue::CONTINUE,
                    Hop::Stop(_) => return ReturnValue::CANCEL,
                    Hop::Look(host) => host,
                };
                if Checked::of(&self.checked).knows(&host, asked) {
                    return ReturnValue::CONTINUE;
                }
                if LOOKING.fetch_add(1, Relaxed) >= LOOKING_MOST {
                    LOOKING.fetch_sub(1, Relaxed);
                    return ReturnValue::CANCEL;
                }
                let (callback, checked) = (callback.clone(), self.checked.clone());
                std::thread::spawn(move || {
                    let found = look_up(&host);
                    LOOKING.fetch_sub(1, Relaxed);
                    let mut checked = Checked::of(&checked);
                    // The reach as it is now; held no more, the one it was asked at.
                    let reach = checked.reach.unwrap_or(asked);
                    if agent_resolved(&found, reach).is_err() {
                        return callback.cancel();
                    }
                    checked.passed(host, reach);
                    callback.cont();
                });
                ReturnValue::CONTINUE_ASYNC
            }
        }
    }

    // A video beside the user's own HTML file (`file:`): one Chromium cannot decode is converted.
    wrap_resource_request_handler! {
        struct Videos { path: std::path::PathBuf }

        impl ResourceRequestHandler {
            // The binding's default refuses it.
            fn on_before_resource_load(
                &self,
                _browser: Option<&mut Browser>,
                _frame: Option<&mut cef::Frame>,
                _request: Option<&mut Request>,
                _callback: Option<&mut Callback>,
            ) -> ReturnValue {
                ReturnValue::CONTINUE
            }

            fn resource_handler(
                &self,
                _browser: Option<&mut Browser>,
                _frame: Option<&mut cef::Frame>,
                _request: Option<&mut Request>,
            ) -> Option<ResourceHandler> {
                // A link is followed, as Chromium does.
                clip(&std::fs::canonicalize(&self.path).ok()?, self.path.clone(), "video/mp4")
            }
        }
    }

    wrap_request_handler! {
        struct Certs { painter: Painter, checked: Shared }

        impl RequestHandler {
            // A web page's renderer ended: its pane and a task's tools say so, until it goes somewhere.
            fn on_render_process_terminated(
                &self,
                _browser: Option<&mut Browser>,
                status: TerminationStatus,
                error_code: ::std::os::raw::c_int,
                _error_string: Option<&CefString>,
            ) {
                ended(&self.painter, "web", status, error_code);
            }

            // A document is there: the page is back.
            fn on_document_available_in_main_frame(&self, _browser: Option<&mut Browser>) {
                self.painter.frame.borrow_mut().stopped = None;
            }

            // Each step of a page a task holds, checked at its profile's reach (`Guard::step`).
            fn on_before_browse(
                &self,
                browser: Option<&mut Browser>,
                frame: Option<&mut cef::Frame>,
                request: Option<&mut Request>,
                user_gesture: ::std::os::raw::c_int,
                is_redirect: ::std::os::raw::c_int,
            ) -> ::std::os::raw::c_int {
                let main = frame.is_none_or(|frame| frame.is_main() != 0);
                let (url, get) = request.map_or((String::new(), true), |request| {
                    let method = CefString::from(&request.method()).to_string();
                    (CefString::from(&request.url()).to_string(), method.eq_ignore_ascii_case("GET"))
                });
                if super::file_sealed(&url) {
                    return 1;
                }
                let mut painted = self.painter.frame.borrow_mut();
                match main {
                    true => painted.guard.step(&url, is_redirect != 0, (get, user_gesture != 0)),
                    false => painted.guard.frame_step(&url, &main_url(browser)),
                }
            }

            // On Chromium's IO thread: `painter` is the main thread's, never touched here.
            fn resource_request_handler(
                &self,
                browser: Option<&mut Browser>,
                _frame: Option<&mut cef::Frame>,
                request: Option<&mut Request>,
                is_navigation: ::std::os::raw::c_int,
                _is_download: ::std::os::raw::c_int,
                _request_initiator: Option<&CefString>,
                _disable_default_handling: Option<&mut ::std::os::raw::c_int>,
            ) -> Option<ResourceRequestHandler> {
                let request = request?;
                if is_navigation == 0 && request.resource_type() == ResourceType::MEDIA {
                    let path = crate::videos::asked(&main_url(browser), &CefString::from(&request.url()).to_string())?;
                    return Some(Videos::new(path));
                }
                // Every navigation but the page's own (an `<object>`'s too), whatever its type is called.
                let framed = is_navigation != 0 && request.resource_type() != ResourceType::MAIN_FRAME;
                framed.then(|| Framed::new(self.checked.clone()))
            }

            // A dev server's own certificate (self-signed, `vite --https`) on this Mac passes where the
            // pane was sent, or from a page there (`ax_web::certificate_passes`); else refused.
            fn on_certificate_error(
                &self,
                browser: Option<&mut Browser>,
                _cert_error: Errorcode,
                request_url: Option<&CefString>,
                _ssl_info: Option<&mut Sslinfo>,
                callback: Option<&mut Callback>,
            ) -> ::std::os::raw::c_int {
                let url = request_url.map(CefString::to_string).unwrap_or_default();
                // The page it leaves: not yet the new one, which waits on this answer.
                let from = browser.and_then(|browser| browser.main_frame()).map(|frame| CefString::from(&frame.url()).to_string());
                let asked = self.painter.frame.borrow().asked.clone();
                let passes = ottospace_core::ax_web::certificate_passes(&url, asked.as_deref(), from.as_deref());
                match callback.filter(|_| passes) {
                    Some(callback) => {
                        callback.cont();
                        1
                    }
                    None => 0,
                }
            }
        }
    }

    fn local_target(requested: u32) -> Option<LocalTarget> {
        let mac = PermissionRequestTypes::LOOPBACK_NETWORK.get_raw();
        let network = PermissionRequestTypes::LOCAL_NETWORK.get_raw();
        match requested {
            0 => None,
            _ if requested == mac => Some(LocalTarget::ThisMac),
            _ if requested & !(mac | network) == 0 => Some(LocalTarget::Network),
            _ => None,
        }
    }

    /// Both answers a profile keeps for a site (`LocalAnswer`).
    const LOCAL_KEPT: [ContentSettingTypes; 2] =
        [ContentSettingTypes::LOOPBACK_NETWORK, ContentSettingTypes::LOCAL_NETWORK];

    /// What `browser`'s profile keeps for `site`, by permission.
    fn local_settings(browser: &Browser, site: &str) -> Vec<(ContentSettingTypes, ContentSettingValues)> {
        let Some(context) = browser.host().and_then(|host| host.request_context()) else { return Vec::new() };
        let site = CefString::from(site);
        LOCAL_KEPT.into_iter().map(|kind| (kind, context.content_setting(Some(&site), Some(&site), kind))).collect()
    }

    fn is_kept(value: ContentSettingValues) -> bool {
        value == ContentSettingValues::ALLOW || value == ContentSettingValues::BLOCK
    }

    /// `site`'s answers in `browser`'s profile put as `settings` says: with none kept, it asks again.
    fn local_put(browser: &Browser, site: &str, settings: Vec<(ContentSettingTypes, ContentSettingValues)>) {
        let Some(context) = browser.host().and_then(|host| host.request_context()) else { return };
        let site = CefString::from(site);
        for (kind, value) in settings {
            let value = if is_kept(value) { value } else { ContentSettingValues::DEFAULT };
            context.set_content_setting(Some(&site), Some(&site), kind, value);
        }
    }

    /// The origin of the web page `page` shows.
    fn page_site(page: &Page) -> Option<String> {
        let url = page.browser.main_frame().map(|frame| CefString::from(&frame.url()).to_string())?;
        ottospace_core::ax_web::site(&url)
    }

    /// Whether `page`'s profile keeps an answer for its site: said at the next look.
    fn local_read(page: &Page) {
        let kept = page_site(page)
            .is_some_and(|site| local_settings(&page.browser, &site).into_iter().any(|(_, value)| is_kept(value)));
        page.frame.borrow_mut().local_said.push(super::LocalSaid::Kept(kept));
        super::PAINTED.ring();
    }

    /// As `local_read`, for every web page: an answer is its site's in each pane of its profile.
    fn local_read_all(pages: &HashMap<PaneId, Page>) {
        pages.values().filter(|page| page.local.is_none() && page.inspects.is_none()).for_each(local_read);
    }

    wrap_permission_handler! {
        struct Permissions { painter: Painter, web: bool }

        impl PermissionHandler {
            // Left to CEF, a prompt is ignored and the page's request never ends. A web page's ask to load
            // from this Mac or the local network is the user's (`local_access`); any other (notifications, the
            // clipboard, a place) has no card yet: refused at once.
            fn on_show_permission_prompt(
                &self,
                _browser: Option<&mut Browser>,
                prompt_id: u64,
                requesting_origin: Option<&CefString>,
                requested_permissions: u32,
                callback: Option<&mut PermissionPromptCallback>,
            ) -> ::std::os::raw::c_int {
                let Some(callback) = callback else { return 0 };
                let Some(target) = local_target(requested_permissions).filter(|_| self.web) else {
                    callback.cont(PermissionRequestResult::DISMISS);
                    return 1;
                };
                let site = requesting_origin.map(CefString::to_string).unwrap_or_default();
                let site = site.trim_end_matches('/').to_string();
                let mut frame = self.painter.frame.borrow_mut();
                let users = frame.guard.users_page();
                frame.prompts.push((prompt_id, site.clone(), Live::new(callback.clone())));
                frame.local_said.push(super::LocalSaid::Ask { id: prompt_id, site, target, users });
                drop(frame);
                super::PAINTED.ring();
                1
            }

            fn on_dismiss_permission_prompt(
                &self,
                _browser: Option<&mut Browser>,
                prompt_id: u64,
                _result: PermissionRequestResult,
            ) {
                let mut frame = self.painter.frame.borrow_mut();
                let gone: Vec<_> = frame.prompts.extract_if(.., |(id, ..)| *id == prompt_id).collect();
                if !gone.is_empty() {
                    frame.local_said.push(super::LocalSaid::Gone { id: prompt_id });
                    super::PAINTED.ring();
                }
                // Let go once the frame is free: the last hold may answer Chromium.
                drop(frame);
                drop(gone);
            }
        }
    }

    // A page off show opens no file picker over what the user is doing: none is chosen. (Its
    // `alert` and `confirm` Chromium cancels itself: off-screen, they have no window.)
    wrap_dialog_handler! {
        struct Files { painter: Painter }

        impl DialogHandler {
            fn on_file_dialog(
                &self,
                _browser: Option<&mut Browser>,
                _mode: FileDialogMode,
                _title: Option<&CefString>,
                _default_file_path: Option<&CefString>,
                _accept_filters: Option<&mut CefStringList>,
                _accept_extensions: Option<&mut CefStringList>,
                _accept_descriptions: Option<&mut CefStringList>,
                callback: Option<&mut FileDialogCallback>,
            ) -> ::std::os::raw::c_int {
                let refused = self.painter.frame.borrow().off_show;
                // A test run shows none: counted, as if chosen from and cancelled.
                let test = std::env::var_os("OTTOSPACE_E2E").is_some();
                if test && !refused {
                    super::FILE_PICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                match callback.filter(|_| refused || test) {
                    Some(callback) => {
                        callback.cancel();
                        1
                    }
                    None => 0,
                }
            }
        }
    }

    wrap_client! {
        struct PageClient {
            render_handler: RenderHandler,
            life_span_handler: LifeSpanHandler,
            display_handler: DisplayHandler,
            context_menu_handler: ContextMenuHandler,
            keyboard_handler: KeyboardHandler,
            dialog_handler: DialogHandler,
            request_handler: Option<RequestHandler>,
            permission_handler: PermissionHandler,
        }

        impl Client {
            fn dialog_handler(&self) -> Option<DialogHandler> {
                Some(self.dialog_handler.clone())
            }

            fn render_handler(&self) -> Option<RenderHandler> {
                Some(self.render_handler.clone())
            }

            fn life_span_handler(&self) -> Option<LifeSpanHandler> {
                Some(self.life_span_handler.clone())
            }

            fn display_handler(&self) -> Option<DisplayHandler> {
                Some(self.display_handler.clone())
            }

            fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
                Some(self.context_menu_handler.clone())
            }

            fn keyboard_handler(&self) -> Option<KeyboardHandler> {
                Some(self.keyboard_handler.clone())
            }

            fn request_handler(&self) -> Option<RequestHandler> {
                self.request_handler.clone()
            }

            fn permission_handler(&self) -> Option<PermissionHandler> {
                Some(self.permission_handler.clone())
            }
        }
    }

    /// Loads Chromium's library, once, or says why not. `main` calls it before any thread starts: the library
    /// replaces the heap's zone as it loads, and a buffer another thread grows meanwhile aborts the app (#1675).
    pub(crate) fn load() -> Result<(), &'static str> {
        static LOADED: std::sync::OnceLock<Result<(), &'static str>> = std::sync::OnceLock::new();
        *LOADED.get_or_init(|| {
            if std::env::var_os("OTTOSPACE_E2E").is_some() {
                match std::env::var_os("OTTOSPACE_E2E_WEB") {
                    None => return Err(TEST_RUN),
                    // A test's stand-in for a start that failed.
                    Some(web) if web == "fails" => return Err("Chromium's start failed"),
                    Some(_) => {}
                }
            }
            let Ok(exe) = std::env::current_exe() else { return Err("No path to this app") };
            // `LibraryLoader::new` panics on a framework that is not there: looked for first.
            let framework = "../Frameworks/Chromium Embedded Framework.framework/Chromium Embedded Framework";
            if exe.parent().is_none_or(|dir| dir.join(framework).canonicalize().is_err()) {
                return Err(NO_FRAMEWORK);
            }
            // Kept loaded for the app's life.
            let loader = Box::leak(Box::new(library_loader::LibraryLoader::new(&exe, false)));
            if loader.load() { Ok(()) } else { Err("Chromium's framework did not load") }
        })
    }

    impl Pages {
        /// Starts Chromium, once, on the main thread after GPUI made `NSApp` (its class speaks
        /// Chromium's `CrAppProtocol`), as the app starts: started later (in a draw), Chromium's
        /// run-loop observer trips a check and the app crashes. A test run starts none, unless it asks (`OTTOSPACE_E2E_WEB`),
        /// its profile then in the folder it names (`OTTOSPACE_HOME`). `persist`: every profile keeps
        /// its session cookies over a quit (`web_session_cookies`: an imported sign-in's are often session ones).
        pub(crate) fn start(&mut self, persist: bool) {
            if let Pages::Idle = self {
                PERSIST.store(persist, std::sync::atomic::Ordering::Relaxed);
                *self = Pages::started(persist);
            }
        }

        fn started(persist: bool) -> Self {
            if let Err(why) = load() {
                return Pages::Off(why);
            }
            let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
            // Chromium's profile in ottospace's folder: by default CEF writes ~/Library/Application Support/CEF.
            let Some(home) = crate::config::loaded().and_then(|config| config.home.clone()) else {
                return Pages::Off("No Taloplex folder to keep the browser's profile in");
            };
            // Its symlinks resolved, as Chromium resolves them (`/var` → `/private/var`): a profile's
            // folder is refused unless it is in this one as Chromium spells it.
            let root = home.join("web");
            let _ = std::fs::create_dir_all(&root);
            let root = std::fs::canonicalize(&root).unwrap_or(root);
            let _ = ROOT.set(root.clone());
            let mut settings = Settings {
                root_cache_path: root.to_string_lossy().as_ref().into(),
                windowless_rendering_enabled: 1,
                external_message_pump: 1,
                ..Default::default()
            };
            // The default profile's folder named (`<home>/web/Default`), so its cookies stay on disk;
            // session ones too only with `web_session_cookies`.
            settings.cache_path = root.join("Default").to_string_lossy().as_ref().into();
            settings.persist_session_cookies = persist.into();
            let args = Args::new();
            let started = initialize(
                Some(args.as_main_args()),
                Some(&settings),
                Some(&mut HostApp::new(Pumper::new(Host))),
                std::ptr::null_mut(),
            );
            if started != 1 {
                return Pages::Off("Chromium's start failed");
            }
            pump();
            // A quit waits for Chromium to shut down, outside GPUI's quit (`quitting`).
            ottospace_mac::quit::hold(quitting);
            Pages::Running(HashMap::new())
        }

        pub(crate) fn running(&self) -> bool {
            matches!(self, Pages::Running(_))
        }

        /// Why Chromium does not run, and whether starting the app again may help. None while it runs.
        pub(crate) fn off(&self) -> Option<(&'static str, bool)> {
            match self {
                Pages::Off(why) => Some((why, ![TEST_RUN, NO_FRAMEWORK].contains(why))),
                Pages::Idle | Pages::Running(_) => None,
            }
        }

        /// A page for each web pane in `panes` (pane, url, profile, loads unseen: a task's agent opened
        /// it, on show and live (`Model::web_paints`), focused); the page of
        /// a pane gone is closed, and one not live is hidden: Chromium paints nothing for it
        /// meanwhile. The focused one's page has the keyboard: its caret blinks, its fields take
        /// keys. A pane whose profile changed has its page closed, and opened again in that one.
        /// Each of `tools` gets its page's DevTools once both are open, and loses them with it.
        pub(crate) fn sync(
            &mut self,
            panes: Vec<(PaneId, &str, Option<&str>, bool, super::Seen, bool)>,
            tools: Vec<super::Tools>,
            local: Vec<super::Local>,
            desks: Vec<super::Desk>,
        ) {
            let Pages::Running(pages) = self else { return };
            pages.retain(|pane, page| {
                // A DevTools page is judged below, once the pages it inspects are.
                if page.inspects.is_some() {
                    return true;
                }
                // A page of ours: kept while its pane is there on the same file.
                let kept = match &page.local {
                    Some(url) => {
                        local.iter().any(|(id, of, .., page)| {
                            id == pane
                                && of.as_deref().is_some_and(|path| super::opened_as(url, &super::page_url(page, path)))
                        }) || desks.iter().any(|(id, of, _)| id == pane && of == url)
                    }
                    None => panes.iter().any(|(id, _, profile, ..)| id == pane && *profile == page.profile.as_deref()),
                };
                if !kept && let Some(host) = page.browser.host() {
                    host.close_browser(1);
                }
                if !kept {
                    ASKED.with_borrow_mut(|asked| page.asked.iter().for_each(|id| drop(asked.remove(id))));
                    // What waits on it is told (`applets_opened`).
                    super::PAINTED.ring();
                }
                kept
            });
            DESKS.with_borrow_mut(|all| all.retain(|url, _| desks.iter().any(|(_, of, _)| of == url)));
            // A page of ours closed: its bytes go (opened again, it reads its file again).
            if let Ok(mut served) = SERVED.lock()
                && let Some(served) = served.as_mut()
            {
                served.retain(|url, _| pages.values().any(|page| page.local.as_ref() == Some(url)));
            }
            for (pane, url, profile, unseen, seen, _) in &panes {
                // None for a pane with no address yet (⌘B's): its first address opens it. A page
                // made blank and sent somewhere after held Chromium's shutdown up for seconds.
                // Only once on show: a restored tab not looked at contacts no site. A task's agent's
                // `web_open` loads at once: it asked for that page.
                if !pages.contains_key(pane)
                    && !url.is_empty()
                    && (seen.drawn || *unseen)
                    && let Some(page) = open(url, *profile, false)
                {
                    // The user's first address (`load`): its navigation theirs; a task's or a restored one's not.
                    page.frame.borrow_mut().guard.ui_at = FIRST.with_borrow_mut(|first| first.remove(pane));
                    pages.insert(*pane, page);
                }
            }
            // A report in our colours, loaded again in another theme's, from the bytes it was opened with.
            for page in pages.values_mut().filter(|page| page.theme.is_some_and(|theme| theme != crate::look::id())) {
                page.theme = Some(crate::look::id());
                // An app, or a task's steps, keeps what it is doing: only its colours change.
                if page.local.as_deref().is_some_and(|url| super::is_app(url) || is_steps(url)) {
                    page.run(&super::theme_script());
                } else {
                    page.browser.reload();
                }
            }
            for (pane, path, shown, _, of) in &local {
                if !pages.contains_key(pane)
                    && *shown
                    && let Some(path) = path
                    && let Some(page) = open_local(path, of)
                {
                    pages.insert(*pane, page);
                }
            }
            for (pane, url, shown) in &desks {
                if *shown
                    && !pages.contains_key(pane)
                    && let Some(page) = open_desk(url)
                {
                    pages.insert(*pane, page);
                }
            }
            // Each page's browser, by pane: DevTools are kept while the one they inspect is open.
            let inspected: HashMap<PaneId, (i32, Option<BrowserHost>)> = pages
                .iter()
                .filter(|(_, p)| p.inspects.is_none())
                .map(|(id, p)| (*id, (p.browser.identifier(), p.browser.host())))
                .collect();
            let host_of =
                |inspects: i32| inspected.values().find(|(id, _)| *id == inspects).and_then(|(_, h)| h.clone());
            pages.retain(|pane, page| {
                let Some(inspects) = page.inspects else { return true };
                let kept = tools
                    .iter()
                    .any(|(id, of, ..)| id == pane && inspected.get(of).map(|(id, _)| *id) == Some(inspects));
                if kept {
                    return true;
                }
                if let Some(host) = page.browser.host() {
                    host.close_browser(1);
                }
                if let Some((link, ..)) = page.relay.take() {
                    bridge(false, |bridge| bridge.forget(link));
                    RELAYED.with_borrow_mut(|relayed| relayed.retain(|_, (of, ..)| *of != link));
                }
                // Its page lives on: what DevTools turned on goes off.
                if let Some(host) = host_of(inspects) {
                    left_off(&host);
                }
                false
            });
            // DevTools on show, its page open: Chromium's DevTools page, linked to it.
            for (pane, of, shown, _) in &tools {
                if !*shown || pages.contains_key(pane) || QUIT.get().is_some() {
                    continue;
                }
                let Some((inspects, Some(host))) = inspected.get(of).cloned() else { continue };
                let Some(Some((link, address))) = bridge(true, |bridge| bridge.link()) else { continue };
                let url = format!("devtools://devtools/bundled/devtools_app.html?ws={address}");
                let Some(mut page) = open(&url, None, true) else {
                    bridge(false, |bridge| bridge.forget(link));
                    continue;
                };
                page.inspects = Some(inspects);
                let listener = host.add_dev_tools_message_observer(Some(&mut Relay::new(link))).map(Live::new);
                page.relay = Some((link, 0, listener));
                pages.insert(*pane, page);
            }
            // What each DevTools page sent: to the page it inspects while still linked, its id one of ours.
            for (link, number, mut text) in bridge(false, |bridge| bridge.take()).unwrap_or_default() {
                let page = pages.values_mut().find(|p| p.relay.as_ref().is_some_and(|(of, ..)| *of == link));
                let Some(page) = page else { continue };
                let Some(host) = page.inspects.and_then(host_of) else { continue };
                // A new connection (DevTools reloaded): the session as if none had been, and the
                // older one's answers dropped.
                if let Some((_, heard, _)) = page.relay.as_mut()
                    && *heard != number
                {
                    *heard = number;
                    left_off(&host);
                    RELAYED.with_borrow_mut(|relayed| relayed.retain(|_, (of, ..)| *of != link));
                }
                let Some((at, _)) = crate::devtools_bridge::top_id(&text) else { continue };
                let id = RELAY_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                RELAYED
                    .with_borrow_mut(|relayed| relayed.insert(id.into(), (link, number, text[at.clone()].to_string())));
                text.replace_range(at, &id.to_string());
                host.send_dev_tools_message(Some(text.as_bytes()));
            }
            let both = |shown: bool| super::Seen { shown, drawn: shown, live: shown };
            let states = panes.iter().map(|(pane, .., seen, focused)| (*pane, *seen, *focused));
            let states = states.chain(local.iter().map(|(pane, _, shown, focused, _)| (*pane, both(*shown), *focused)));
            for (pane, seen, focused) in
                states.chain(tools.iter().map(|(pane, _, shown, focused)| (*pane, both(*shown), *focused)))
            {
                if let Some(page) = pages.get_mut(&pane) {
                    paints(page, seen);
                }
                if let Some(page) = pages.get_mut(&pane)
                    && page.focused != focused
                    && let Some(host) = page.browser.host()
                {
                    page.focused = focused;
                    host.set_focus(focused.into());
                }
            }
        }

        /// Pane `pane`'s page live or hidden now (`Effect::WebPaints`), not at the next `sync`.
        pub(crate) fn paints(&mut self, pane: PaneId, seen: super::Seen) {
            if let Pages::Running(pages) = self
                && let Some(page) = pages.get_mut(&pane)
            {
                paints(page, seen);
            }
        }

        /// The pointer over pane `pane`, at `at` in the window, to its page.
        pub(crate) fn pointer(&self, pane: PaneId, at: Point<Pixels>, pointer: Pointer, modifiers: Modifiers) {
            if matches!(pointer, Pointer::Press { .. }) {
                self.by_user(pane, false);
            }
            let Pages::Running(pages) = self else { return };
            // Another version loads under the last picture: a click on what is seen is not for it.
            if let Some(page) = pages.get(&pane).filter(|page| !page.frame.borrow().held) {
                match pointer {
                    Pointer::Press { button, clicks } => {
                        let left = button == MouseButton::Left && !modifiers.control;
                        let doc = self.applet_doc_of(pane).filter(|_| left);
                        let mut frame = page.frame.borrow_mut();
                        frame.began |= clicks <= 1;
                        let doc = doc.filter(|_| frame.began);
                        (frame.clicked, frame.pressed) = (None, doc.map(|doc| (at, doc)));
                    }
                    Pointer::Release { button: MouseButton::Left, .. } => {
                        let mut frame = page.frame.borrow_mut();
                        let pressed = frame.pressed.take().filter(|_| frame.drag.is_none());
                        drop(frame);
                        if let Some((from, doc)) = pressed
                            && (at - from).magnitude() <= CLICK
                        {
                            self.applet_click(pane, Some(&doc), modifiers.platform);
                        }
                    }
                    // Gone further is a drag, back where it began or not.
                    Pointer::Move(_) => {
                        page.frame.borrow_mut().pressed.take_if(|(from, _)| (at - *from).magnitude() > CLICK);
                    }
                    Pointer::Leave => page.frame.borrow_mut().pressed = None,
                    _ => {}
                }
                press(page, at, pointer, modifiers);
            }
        }

        /// The user clicked (pressed in document `of`), or pressed ↵, in pane `pane`'s page: an app's may open one page
        /// by it.
        fn applet_click(&self, pane: PaneId, of: Option<&str>, cmd: bool) {
            if let Some(doc) = self.applet_doc_of(pane).filter(|doc| of.is_none_or(|of| of == doc))
                && let Pages::Running(pages) = self
                && let Some(page) = pages.get(&pane)
            {
                let mut frame = page.frame.borrow_mut();
                let turn = frame.turn;
                frame.clicked = Some(super::Click { at: std::time::Instant::now(), doc, turn, cmd });
            }
        }

        /// The user's click in document `doc` of app pane `pane`, taken by what the page said at `said`. None: none lately
        /// before that (`ax_web::users_click`), or it was taken already.
        pub(crate) fn applet_clicked(&self, pane: PaneId, doc: &str, said: std::time::Instant) -> Option<super::Click> {
            let Pages::Running(pages) = self else { return None };
            let mut frame = pages.get(&pane)?.frame.borrow_mut();
            let click = frame.clicked.take_if(|click| click.at <= said && click.doc == doc)?;
            let task = frame.guard.task_at.map(|at| at.elapsed());
            ottospace_core::ax_web::users_click(click.at.elapsed(), task).then_some(click)
        }

        /// Whether `click`, taken, may still open a page: lately made, in the page as it still is.
        pub(crate) fn applet_click_holds(&self, pane: PaneId, click: &super::Click) -> bool {
            let Pages::Running(pages) = self else { return false };
            pages.get(&pane).is_some_and(|page| page.frame.borrow().turn == click.turn)
                && self.applet_doc(pane, &click.doc).is_some()
                && ottospace_core::ax_web::users_click(click.at.elapsed(), None)
        }

        /// The user answered an app's dialog, for its other panes too, or left Design (`Frame.turn`).
        pub(crate) fn applets_turn(&self) {
            let Pages::Running(pages) = self else { return };
            for page in pages.values() {
                page.frame.borrow_mut().turned();
            }
        }

        /// The conversation page at `host` (`chat_page`): opened once `open` (the flag on; the shown
        /// conversation's before any shows, kept warm); hidden while not `shown`: Chromium paints
        /// nothing for it meanwhile.
        /// `size`: its place's size until it is laid out there.
        pub(crate) fn chat_sync(&mut self, host: ChatHost, open: bool, shown: bool, size: Option<(i32, i32)>) {
            if !self.running() {
                return;
            }
            CHAT.with_borrow_mut(|chat| {
                if !chat.contains_key(&host) && open {
                    crate::chat_trace::mark("page_open", || serde_json::json!({}));
                    if let Some(page) = open_ours(crate::chat_page::url(), true) {
                        let again = AGAIN.with_borrow_mut(|again| again.remove(&host));
                        let mut frame = page.frame.borrow_mut();
                        (frame.again, frame.mute) = (again, frames_lost(again));
                        drop(frame);
                        chat.insert(host, page);
                    }
                    crate::chat_trace::mark("page_opened", || serde_json::json!({}));
                }
                let Some(page) = chat.get_mut(&host) else { return };
                let mut frame = page.frame.borrow_mut();
                let resized = size.filter(|size| !frame.laid && frame.size != *size);
                if let Some(size) = resized {
                    frame.size = size;
                }
                drop(frame);
                if resized.is_some()
                    && let Some(host) = page.browser.host()
                {
                    host.was_resized();
                }
                // Never hidden from Chromium (a hidden page drops its tiles and takes ~60 ms to show
                // again): off show it is sent no begin frames, so it paints nothing (`pace`). Its
                // first paint, warming its renderer and raster, happens off show.
                if page.hidden == shown {
                    page.hidden = !shown;
                    crate::chat_trace::mark("was_hidden", || serde_json::json!({ "hidden": !shown }));
                    page.run(&format!("window.__shown = {shown}"));
                    if shown {
                        // Its time off show is no wait.
                        let mut frame = page.frame.borrow_mut();
                        (frame.waiting, frame.asks) = (None, 0);
                        drop(frame);
                        begin(page);
                    }
                }
            });
        }

        /// The conversation page at `host` closes: its pane shows it no more.
        pub(crate) fn chat_close(&self, host: ChatHost) {
            let page = CHAT.with_borrow_mut(|chat| chat.remove(&host));
            if let Some(browser) = page.as_ref().and_then(|page| page.browser.host()) {
                browser.close_browser(1);
            }
        }

        /// Whether the page at `host` drew its conversation: `None` while it has none to draw yet.
        pub(crate) fn chat_await(&self, host: ChatHost, shown: Option<bool>) {
            CHAT.with_borrow(|chat| {
                let Some(page) = chat.get(&host) else { return };
                let mut frame = page.frame.borrow_mut();
                frame.again &= shown != Some(true);
                let awaited = shown == Some(false);
                if awaited != frame.awaited {
                    (frame.awaited, frame.asks) = (awaited, 0);
                    drop(frame);
                    if awaited {
                        begin(page);
                    }
                }
            });
        }

        /// The conversation pages Chromium paints no more (`Frame::lost`): the workspace opens them
        /// again (`chat_again`).
        pub(crate) fn chat_lost(&self) -> Vec<ChatHost> {
            let lost = |page: &Page| {
                let frame = page.frame.borrow();
                frame.lost() && frame.stopped.is_none() && !page.hidden
            };
            CHAT.with_borrow(|chat| chat.iter().filter(|(_, page)| lost(page)).map(|(host, _)| *host).collect())
        }

        /// The next page opened at `host` stands for a lost one.
        pub(crate) fn chat_again(&self, host: ChatHost) {
            AGAIN.with_borrow_mut(|again| again.insert(host));
        }

        /// The pages at `a` and `b` change places (one may be none: the other moves): a
        /// conversation's page goes with it to its new host, drawn already.
        pub(crate) fn chat_swap(&self, a: ChatHost, b: ChatHost) {
            CHAT.with_borrow_mut(|chat| {
                let (at_a, at_b) = (chat.remove(&a), chat.remove(&b));
                for (host, page) in [(b, at_a), (a, at_b)] {
                    if let Some(page) = page {
                        chat.insert(host, page);
                    }
                }
            });
        }

        /// `script` run in the conversation page at `host`.
        pub(crate) fn chat_run(&self, host: ChatHost, script: &str) {
            CHAT.with_borrow(|chat| {
                if let Some(page) = chat.get(&host) {
                    page.run(script);
                }
            });
        }

        /// Each app's asks since the last take, by its pane.
        pub(crate) fn applet_take(&self) -> Vec<(PaneId, String, std::time::Instant)> {
            self.posted(|url| !is_steps(url))
        }

        /// What the steps' pages said since the last take.
        pub(crate) fn steps_take(&self) -> Vec<(PaneId, String)> {
            self.posted(is_steps).into_iter().map(|(pane, line, _)| (pane, line)).collect()
        }

        /// What the pages of ours whose address passes `of` posted, and when. Apps' and steps' alone do (`Shapes`).
        fn posted(&self, of: impl Fn(&str) -> bool) -> Vec<(PaneId, String, std::time::Instant)> {
            let Pages::Running(pages) = self else { return Vec::new() };
            let said = pages.iter().filter(|(_, page)| !page.frame.borrow().posted.is_empty());
            let said = said.filter(|(_, page)| page.local.as_deref().is_some_and(&of));
            let taken = said.map(|(pane, page)| (*pane, std::mem::take(&mut page.frame.borrow_mut().posted)));
            taken.flat_map(|(pane, lines)| lines.into_iter().map(move |(line, at)| (pane, line, at))).collect()
        }

        /// The bytes app pane `pane`'s page is of.
        pub(crate) fn served(&self, pane: PaneId) -> Option<std::sync::Arc<[u8]>> {
            let Pages::Running(pages) = self else { return None };
            let url = pages.get(&pane)?.local.as_ref()?;
            SERVED.lock().ok()?.as_ref()?.get(url).map(|page| page.own.clone())
        }

        /// Whether `doc` is app pane `pane`'s document now, and which load of Design it then is. None: it is of a page
        /// before this one, or made up.
        pub(crate) fn applet_doc(&self, pane: PaneId, doc: &str) -> Option<Option<u64>> {
            let Pages::Running(pages) = self else { return None };
            let url = pages.get(&pane)?.local.as_ref()?;
            let served = SERVED.lock().ok()?;
            let page = served.as_ref()?.get(url).filter(|page| !doc.is_empty() && page.doc == doc)?;
            Some(page.load)
        }

        /// App pane `pane`'s document.
        pub(crate) fn applet_doc_of(&self, pane: PaneId) -> Option<String> {
            let Pages::Running(pages) = self else { return None };
            let url = pages.get(&pane)?.local.as_ref()?;
            let served = SERVED.lock().ok()?;
            let page = served.as_ref()?.get(url).filter(|page| !page.doc.is_empty())?;
            Some(page.doc.clone())
        }

        /// `script` run in pane `pane`'s page, if it is an app's.
        pub(crate) fn applet_run(&self, pane: PaneId, script: &str) {
            let Pages::Running(pages) = self else { return };
            if let Some(page) = pages.get(&pane).filter(|page| page.local.as_deref().is_some_and(super::is_app)) {
                page.run(script);
            }
        }

        /// `script` run in pane `pane`'s page, if it is a task's steps.
        pub(crate) fn steps_run(&self, pane: PaneId, script: &str) {
            let Pages::Running(pages) = self else { return };
            if let Some(page) = pages.get(&pane).filter(|page| page.local.as_deref().is_some_and(is_steps)) {
                page.run(script);
            }
        }

        /// Where app pane `pane`'s page is drawn, in the window. None while another version loads under its last picture.
        pub(crate) fn applet_bounds(&self, pane: PaneId) -> Option<gpui::Bounds<Pixels>> {
            let Pages::Running(pages) = self else { return None };
            let page = pages.get(&pane).filter(|page| page.local.as_deref().is_some_and(super::is_app))?;
            let frame = page.frame.borrow();
            (!frame.held)
                .then(|| gpui::Bounds::new(frame.origin, gpui::size(px(frame.size.0 as f32), px(frame.size.1 as f32))))
        }

        /// App pane `pane` loads `bytes`, as load `n` of Design; its picture stays until `applet_shown`.
        /// `anew`: in a page opened anew, as the one there crashed or hangs, or what it stored is not for this one.
        pub(crate) fn applet_show(&mut self, pane: PaneId, bytes: Vec<u8>, n: u64, anew: bool) {
            let Pages::Running(pages) = self else { return };
            let Some(page) = pages.get(&pane) else { return };
            let Some(mut url) = page.local.clone().filter(|url| super::is_app(url)) else { return };
            let random = |bytes| crate::collect::random_hex(bytes).unwrap_or_default();
            if anew && let Some(again) = super::opened_again(&url, &random(8)) {
                url = again;
            }
            if let Ok(mut served) = SERVED.lock()
                && let Some(served) = served.as_mut()
            {
                // No random bytes: no word, so no line of its is heard.
                let of = url.strip_prefix(super::APP).and_then(|host| host.get(..16)).unwrap_or_default();
                let doc = Some(random(16)).filter(|word| !word.is_empty()).map(|word| format!("{of}{word}"));
                let doc = doc.unwrap_or_default();
                served.insert(url.clone(), Bytes { own: bytes.into(), sheet: None, steps: false, load: Some(n), doc });
            }
            if anew {
                if let Some(host) = page.browser.host() {
                    host.close_browser(1);
                }
                match local_context()
                    .and_then(|of| open_in(&url, Some(of), None, Opened::Local(url.clone(), false, true)))
                {
                    Some(page) => pages.insert(pane, page),
                    None => pages.remove(&pane),
                };
                return;
            }
            page.frame.borrow_mut().held = true;
            // Where it is scrolled and what is typed in it, for the next version to take up.
            page.run("window.__ottoHold?.()");
            page.browser.reload();
        }

        /// Pane `pane`'s page is drawn again, painted anew.
        pub(crate) fn applet_shown(&self, pane: PaneId) {
            let Pages::Running(pages) = self else { return };
            let Some(page) = pages.get(&pane) else { return };
            page.frame.borrow_mut().held = false;
            if let Some(host) = page.browser.host() {
                host.invalidate(PaintElementType::default());
            }
        }

        /// Where a conversation page is open.
        pub(crate) fn chat_hosts(&self) -> Vec<ChatHost> {
            CHAT.with_borrow(|chat| chat.keys().copied().collect())
        }

        /// The messages of the conversation page at `host` since the last take.
        pub(crate) fn chat_take(&self, host: ChatHost) -> Vec<(String, std::time::Instant)> {
            CHAT.with_borrow(|chat| chat.get(&host).map(|page| std::mem::take(&mut page.frame.borrow_mut().posted)))
                .unwrap_or_default()
        }

        /// The conversation page at `host`, following its place's size; None while it is not open, or
        /// once its renderer quit (`chat_stopped`). Not `painted`: laid out, its picture left out (an
        /// old one of another size would show stretched: the new-task box opening).
        pub(crate) fn chat_body(&self, host: ChatHost, painted: bool) -> Option<AnyElement> {
            let open = |page: &&Page| page.frame.borrow().stopped.is_none();
            CHAT.with_borrow(|chat| chat.get(&host).filter(open).map(|page| drawn(page, painted)))
        }

        /// Why the conversation page at `host` is not shown: its renderer ended (`Local`). None: it
        /// did not.
        pub(crate) fn chat_stopped(&self, host: ChatHost) -> Option<PageStop> {
            CHAT.with_borrow(|chat| chat.get(&host).and_then(|page| page.frame.borrow().stopped))
        }

        /// Why pane `pane`'s page is not shown: its renderer ended (`Local`, `Certs`).
        pub(crate) fn stopped(&self, pane: PaneId) -> Option<PageStop> {
            let Pages::Running(pages) = self else { return None };
            pages.get(&pane).and_then(|page| page.frame.borrow().stopped)
        }

        /// Pane `pane`'s page came back: a task's load of it committed.
        pub(crate) fn revived(&self, pane: PaneId) {
            if let Pages::Running(pages) = self
                && let Some(page) = pages.get(&pane)
            {
                page.frame.borrow_mut().stopped = None;
            }
        }

        /// Pane `pane`'s page goes, so the next `sync` opens it again, its file read again (a reload
        /// after a crash; an agent's open of the file again).
        pub(crate) fn reopen(&mut self, pane: PaneId) {
            let Pages::Running(pages) = self else { return };
            if let Some(host) = pages.remove(&pane).and_then(|page| page.browser.host()) {
                host.close_browser(1);
            }
        }

        /// The pointer over the conversation page at `host`, at `at` in the window.
        pub(crate) fn chat_pointer(&self, host: ChatHost, at: Point<Pixels>, pointer: Pointer, modifiers: Modifiers) {
            CHAT.with_borrow(|chat| {
                if let Some(page) = chat.get(&host) {
                    press(page, at, pointer, modifiers);
                    begin(page);
                }
            });
        }

        /// The user's right press at `at` over the conversation page at `host`: the page says what link is there
        /// (`Ask::Link`). Never Chromium's own menu.
        pub(crate) fn chat_menu(&self, host: ChatHost, at: Point<Pixels>) {
            let from = CHAT.with_borrow(|chat| chat.get(&host).map(|page| at - page.frame.borrow().origin));
            if let Some(from) = from {
                self.chat_run(host, &format!("window.chatMenu({}, {})", f32::from(from.x), f32::from(from.y)));
            }
        }

        /// The pointer's shape over the conversation page at `host`, as it asks.
        pub(crate) fn chat_cursor(&self, host: ChatHost) -> gpui::CursorStyle {
            CHAT.with_borrow(|chat| chat.get(&host).map_or(gpui::CursorStyle::Arrow, |page| page.frame.borrow().cursor))
        }

        /// When the conversation page at `host` last painted a frame.
        pub(crate) fn chat_painted(&self, host: ChatHost) -> Option<std::time::Instant> {
            CHAT.with_borrow(|chat| chat.get(&host).and_then(|page| page.frame.borrow().painted))
        }

        /// The paints so far of the conversation page at `host` (`chat_trace`).
        pub(crate) fn chat_seq(&self, host: ChatHost) -> u64 {
            CHAT.with_borrow(|chat| chat.get(&host).map_or(0, |page| page.frame.borrow().seq))
        }

        /// The conversation page at `host` is open (loading, or warm), its renderer not quit.
        pub(crate) fn chat_open(&self, host: ChatHost) -> bool {
            CHAT.with_borrow(|chat| chat.get(&host).is_some_and(|page| page.frame.borrow().stopped.is_none()))
        }

        /// The newest paint of the conversation page at `host` is of its size: drawn, it is not stretched.
        pub(crate) fn chat_fits(&self, host: ChatHost) -> bool {
            CHAT.with_borrow(|chat| {
                chat.get(&host).is_some_and(|page| {
                    let frame = page.frame.borrow();
                    frame.laid && frame.fits()
                })
            })
        }

        /// A change on the conversation page at `host` (a push, a message it sent): its frame begins now.
        pub(crate) fn chat_frame(&self, host: ChatHost) {
            CHAT.with_borrow(|chat| {
                if let Some(page) = chat.get(&host) {
                    begin(page);
                }
            });
        }

        /// A whole new frame of the conversation page at `host`, though nothing in it changed: its
        /// paint shows what it drew.
        pub(crate) fn chat_repaint(&self, host: ChatHost) {
            CHAT.with_borrow(|chat| {
                if let Some((page, browser)) = chat.get(&host).and_then(|page| Some((page, page.browser.host()?))) {
                    browser.invalidate(PaintElementType::default());
                    begin(page);
                }
            });
        }

        /// Something on the conversation page at `host` moves (`on`), or nothing does any more: its
        /// frames begin at the display's rate meanwhile, while it shows.
        pub(crate) fn chat_moving(&self, host: ChatHost, on: bool) {
            CHAT.with_borrow(|chat| {
                if let Some(page) = chat.get(&host) {
                    page.frame.borrow_mut().moving = on;
                    pace_at(0.);
                }
            });
        }
    }

    /// `page` live (it paints and takes input) or hidden from Chromium; live and not drawn,
    /// its paints draw no frame of the window.
    fn paints(page: &mut Page, seen: super::Seen) {
        let super::Seen { shown, drawn, live } = seen;
        let mut frame = page.frame.borrow_mut();
        (frame.behind, frame.off_show) = (live && !drawn, !shown);
        drop(frame);
        if page.hidden == live
            && let Some(host) = page.browser.host()
        {
            page.hidden = !live;
            host.was_hidden(page.hidden.into());
        }
    }

    /// A refresh, in seconds: the page's frame rate (`windowless_frame_rate`).
    const REFRESH: f64 = 1. / 60.;
    /// Begin frames sent after a change, one a refresh: its frame can reach the display after it
    /// drew without it (the renderer late, the script still running), or ask for another (a rAF).
    const TRAIN: u32 = 4;
    /// The most begin frames sent after a change while no paint follows (half a second): the
    /// change drew nothing.
    const WAIT: u32 = 30;

    /// A page's wait for a paint: the begin frames sent since it began.
    #[derive(Clone, Copy)]
    struct Waited {
        sent: u32,
        since: std::time::Instant,
    }

    impl Waited {
        fn now() -> Self {
            Waited { sent: 0, since: std::time::Instant::now() }
        }

        /// `WAIT` begin frames went, or their time: macOS may slow the timer (`paced`) to a few a second.
        fn out(self) -> bool {
            self.sent >= WAIT || self.since.elapsed().as_secs_f64() >= f64::from(WAIT) * REFRESH
        }
    }

    /// The most times a page on show with no picture of its size is asked for one again, `WAIT`
    /// apart (10 s): a renderer slower than one `WAIT` (a loaded Mac) left it undrawn for good.
    const ASKS: u8 = 20;
    /// Asks after its script answered before a page is lost (2 s in all): Chromium sometimes paints a browser no
    /// more after its first resize, however often asked (likely a begin frame it never answers).
    const LOST: u8 = 3;
    /// And at most, its script not answering (5 s): it may only be slow (a long conversation).
    const HUNG: u8 = 10;
    /// What a page's script logs when asked whether it runs.
    const ALIVE: &str = "ottospace-alive";
    /// The least time between a change's begin frame and the last, in seconds: a burst is one.
    const GAP: f64 = 0.004;

    /// A change on the conversation's `page`: a frame begins now (or once the last is done, `hold`, has
    /// passed), and the next few, one a refresh (`paced`).
    fn begin(page: &Page) {
        let warming = page.frame.borrow().seq == 0;
        if let Some(host) = page.browser.host().filter(|_| !page.hidden || warming) {
            begin_on(&page.frame, &host);
        }
    }

    fn begin_on(frame: &RefCell<Frame>, host: &BrowserHost) {
        let mut f = frame.borrow_mut();
        f.train = f.train.max(TRAIN);
        // Owed a picture, its count goes on: a pointer moving over it would put off each ask.
        let kept = f.waiting.filter(|waited| f.owed() && waited.sent < WAIT);
        f.waiting = Some(kept.unwrap_or_else(Waited::now));
        let wait = hold(f.sent, GAP);
        drop(f);
        if wait > 0. {
            return pace_at(wait);
        }
        send_begin(frame, host);
        pace_at(REFRESH);
    }

    /// Seconds until the next begin frame may go: `least` after the last (a change's at once, the
    /// paced ones a refresh apart).
    fn hold(at: Option<std::time::Instant>, least: f64) -> f64 {
        let since = at.map_or(f64::MAX, |at| at.elapsed().as_secs_f64());
        if since < least { least - since } else { 0. }
    }

    fn send_begin(frame: &RefCell<Frame>, host: &BrowserHost) {
        let now = Some(std::time::Instant::now());
        let mut f = frame.borrow_mut();
        (f.begun, f.sent) = (now, now);
        drop(f);
        crate::chat_trace::mark("bf", || serde_json::json!({}));
        crate::freeze::stamp(&crate::freeze::PAGE_BEGIN);
        if frame.borrow().muted() {
            return;
        }
        host.send_external_begin_frame();
    }

    /// A test run's conversation pages stop painting once laid out, as Chromium's may
    /// (`OTTOSPACE_E2E_FRAMES_LOST`): `once`, but those opened `again`; `always`, those too.
    fn frames_lost(again: bool) -> bool {
        std::env::var_os("OTTOSPACE_E2E").is_some()
            && std::env::var("OTTOSPACE_E2E_FRAMES_LOST").is_ok_and(|when| !again || when == "always")
    }

    /// The conversation page's frame timer (`pace_at`), made at its first ask.
    static PACE: std::sync::atomic::AtomicPtr<std::ffi::c_void> =
        std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

    /// The timer's turn: each conversation page a begin frame while a change settles
    /// (`Frame::train`) or, on show, something moves; then the next a refresh on. Nothing to do: it
    /// waits for the next ask.
    extern "C" fn paced(_timer: core_foundation::runloop::CFRunLoopTimerRef, _: *mut std::ffi::c_void) {
        let next = CHAT.with_borrow(|chat| chat.values().filter_map(pace).reduce(f64::min));
        if let Some(next) = next {
            pace_at(next);
        }
    }

    /// `page`'s turn of the timer: in how many seconds it needs it again; None, not till asked.
    fn pace(page: &Page) -> Option<f64> {
        let host = page.browser.host()?;
        let mut frame = page.frame.borrow_mut();
        let owed = frame.owed() && !page.hidden && frame.stopped.is_none();
        if owed && frame.waiting.is_some_and(Waited::out) && frame.asks < ASKS {
            (frame.waiting, frame.asks) = (Some(Waited::now()), frame.asks + 1);
            if frame.asks == 1 {
                frame.alive = None;
                if let Some(main) = page.browser.main_frame() {
                    main.execute_java_script(Some(&format!("console.log('{ALIVE}')").as_str().into()), None, 0);
                }
            }
            if frame.lost() {
                super::PAINTED.ring();
            }
            drop(frame);
            resync(&host);
            host.invalidate(PaintElementType::default());
            frame = page.frame.borrow_mut();
        }
        let waits = frame.waiting.is_some_and(|waited| waited.sent < WAIT);
        // Off show nothing is painted, but its first paint.
        let off = page.hidden && frame.seq > 0;
        if off || frame.stopped.is_some() || (frame.train == 0 && !waits && !frame.moving) {
            return None;
        }
        let wait = hold(frame.begun, REFRESH);
        if wait > 0. {
            return Some(wait);
        }
        frame.train = frame.train.saturating_sub(1);
        if let Some(waited) = &mut frame.waiting {
            waited.sent += 1;
        }
        // A refresh after the last one due, not after the timer's late turn: else each turn's lateness
        // adds up (17-18 ms apart, ~57 Hz). Over a quarter refresh late, from now: none goes sooner
        // than 3/4 of one after the last.
        let due = frame.begun.map(|at| at + std::time::Duration::from_secs_f64(REFRESH));
        let due = due.filter(|due| due.elapsed().as_secs_f64() < REFRESH / 4.);
        drop(frame);
        send_begin(&page.frame, &host);
        if let Some(due) = due {
            page.frame.borrow_mut().begun = Some(due);
        }
        Some(hold(page.frame.borrow().begun, REFRESH))
    }

    /// The conversation page's timer fires in `delay` seconds, if that is sooner than it would.
    /// Main thread.
    fn pace_at(delay: f64) {
        use core_foundation::{base::TCFType, date::CFDate, runloop::*};
        let mut timer = PACE.load(std::sync::atomic::Ordering::Acquire);
        if timer.is_null() {
            // Its own dates only (`CFRunLoopTimerSetNextFireDate`): an interval of a day.
            let made =
                CFRunLoopTimer::new(CFDate::now().abs_time() + 86400., 86400., 0, 0, paced, std::ptr::null_mut());
            // SAFETY: a constant of CoreFoundation's.
            CFRunLoop::get_main().add_timer(&made, unsafe { kCFRunLoopDefaultMode });
            timer = made.as_concrete_TypeRef().cast();
            PACE.store(timer, std::sync::atomic::Ordering::Release);
            // Never released: the run loop holds it for the app's life.
            std::mem::forget(made);
        }
        let now = CFDate::now().abs_time();
        let at = now + delay.max(0.);
        // SAFETY: the run loop holds the timer for the app's life.
        unsafe {
            let next = CFRunLoopTimerGetNextFireDate(timer.cast());
            if at < next || next <= now {
                CFRunLoopTimerSetNextFireDate(timer.cast(), at);
            }
        }
    }

    /// The pointer at `at` in the window, to `page`.
    fn press(page: &Page, at: Point<Pixels>, pointer: Pointer, modifiers: Modifiers) {
        let Some(host) = page.browser.host() else { return };
        let at = at - page.frame.borrow().origin;
        let held = match pointer {
            Pointer::Move(button) => button,
            _ => None,
        };
        let event = MouseEvent {
            x: f32::from(at.x) as i32,
            y: f32::from(at.y) as i32,
            modifiers: flags(modifiers) | held.map_or(0, button_flag),
        };
        // Their own right-click (⌃-click too): its menu opens, whatever a task's last one did.
        if let Pointer::Press { button, .. } = pointer
            && (button == MouseButton::Right || modifiers.control)
        {
            page.frame.borrow_mut().presses.pressed((event.x.into(), event.y.into()), false);
        }
        // The user's pointer wins over a task's hover. Not a release: one anywhere in the window comes here.
        if !matches!(pointer, Pointer::Release { .. })
            && let Some(lost) = page.frame.borrow_mut().hover.as_mut()
        {
            *lost = true;
        }
        if page.frame.borrow().drag.is_some() {
            return drag(&page.frame, &host, pointer, &event);
        }
        let button = |button| {
            MouseButtonType::from(match button {
                MouseButton::Right => sys::cef_mouse_button_type_t::MBT_RIGHT,
                MouseButton::Middle => sys::cef_mouse_button_type_t::MBT_MIDDLE,
                _ => sys::cef_mouse_button_type_t::MBT_LEFT,
            })
        };
        match pointer {
            Pointer::Press { button: b, clicks } => {
                host.send_mouse_click_event(Some(&event), button(b), 0, clicks as i32)
            }
            Pointer::Release { button: b, clicks } => {
                host.send_mouse_click_event(Some(&event), button(b), 1, clicks as i32)
            }
            Pointer::Move(_) => host.send_mouse_move_event(Some(&event), 0),
            Pointer::Leave => host.send_mouse_move_event(Some(&event), 1),
            Pointer::Wheel { x, y } => {
                let mut frame = page.frame.borrow_mut();
                let (x, y) = (frame.wheel.0 + x, frame.wheel.1 + y);
                frame.wheel = (x.fract(), y.fract());
                drop(frame);
                host.send_mouse_wheel_event(Some(&event), x.trunc() as i32, y.trunc() as i32)
            }
        }
    }

    impl Pages {
        /// Pane `pane`'s page goes to `url` (the user's address).
        pub(crate) fn load(&self, pane: PaneId, url: &str) {
            self.asked(pane, url);
            self.by_user(pane, true);
            // No page yet (⌘B's first address): it opens at the next sync, the user's.
            if !matches!(self, Pages::Running(pages) if pages.contains_key(&pane)) {
                FIRST.with_borrow_mut(|first| first.insert(pane, std::time::Instant::now()));
            }
            let Pages::Running(pages) = self else { return };
            if let Some(frame) = pages.get(&pane).and_then(|page| page.browser.main_frame()) {
                frame.load_url(Some(&url.into()));
            }
        }

        /// Pane `pane` is sent to `url` (the user's address, a task's `web_go`): a certificate error
        /// there, on this Mac, passes (`ax_web::certificate_passes`).
        pub(crate) fn asked(&self, pane: PaneId, url: &str) {
            if let Pages::Running(pages) = self
                && let Some(page) = pages.get(&pane)
            {
                let mut frame = page.frame.borrow_mut();
                frame.asked = Some(url.to_string());
                // Checked at its reach just now (`web_go`), or the user's: its first step goes.
                frame.guard.cleared = Some(url.to_string());
                frame.guard.file = url.starts_with("file:").then(|| url.to_string());
            }
        }

        /// Each web page's hold (`Model::web_guard`): its steps checked at that reach, or none.
        pub(crate) fn guard(&self, pane: PaneId, (reach, opened): (Option<WebReach>, bool)) {
            if let Pages::Running(pages) = self
                && let Some(page) = pages.get(&pane)
            {
                let guard = &mut page.frame.borrow_mut().guard;
                (guard.reach, guard.opened) = (reach, opened);
                Checked::of(&guard.checked).reach = reach;
            }
        }

        /// Why pane `pane`'s page was left for a blank one (`came`), while it shows that.
        pub(crate) fn left(&self, pane: PaneId) -> Option<&'static str> {
            let Pages::Running(pages) = self else { return None };
            pages.get(&pane).and_then(|page| page.frame.borrow().guard.left)
        }

        /// Name `host` looked up and its answers passed at `reach` (`web_go`, `web_open`): pane `pane`'s
        /// steps there go for a while (`Guard::step`).
        pub(crate) fn checked(&self, pane: PaneId, host: String, reach: WebReach) {
            if let Pages::Running(pages) = self
                && let Some(page) = pages.get(&pane)
            {
                Checked::of(&page.frame.borrow().guard.checked).passed(host, reach);
            }
        }

        /// Why pane `pane`'s last step was stopped (`Guard::step`), until one goes.
        pub(crate) fn refused(&self, pane: PaneId) -> Option<&'static str> {
            let Pages::Running(pages) = self else { return None };
            pages.get(&pane).and_then(|page| page.frame.borrow().guard.refused)
        }

        /// The steps held for a name's lookup, looked up: one whose answers pass at the page's reach
        /// goes there; else it stays, saying why.
        pub(crate) fn looked(&self) {
            let Pages::Running(pages) = self else { return };
            for page in pages.values() {
                let mut frame = page.frame.borrow_mut();
                let guard = &mut frame.guard;
                let Some((number, found)) = guard.looked.lock().ok().and_then(|mut slot| slot.take()) else { continue };
                guard.asking = None;
                // Its step, unless a navigation since dropped it; the next held one asked now.
                let at = guard.held.iter().position(|held| held.number == number);
                let held = at.map(|at| guard.held.remove(at));
                guard.ask();
                // Held no more (Off): the page is the user's again, and goes nowhere by itself.
                let (Some(held), Some(reach)) = (held, guard.reach) else { continue };
                if let Err(why) = ottospace_core::ax_web::agent_resolved(&found, reach) {
                    guard.refused = Some(why);
                    continue;
                }
                Checked::of(&guard.checked).passed(held.host, reach);
                guard.cleared = Some(held.url.clone());
                drop(frame);
                if let Some(target) = page.browser.main_frame() {
                    target.load_url(Some(&held.url.as_str().into()));
                }
            }
        }

        /// The user's own address or ‹ › ↻ (`ui`), or click or key, in pane `pane`: its navigation is
        /// theirs (`ax_web::users_hop`).
        fn by_user(&self, pane: PaneId, ui: bool) {
            super::use_now(pane);
            if let Pages::Running(pages) = self
                && let Some(page) = pages.get(&pane)
            {
                let mut frame = page.frame.borrow_mut();
                let at = if ui { &mut frame.guard.ui_at } else { &mut frame.guard.user_at };
                *at = Some(std::time::Instant::now());
            }
        }

        /// Pane `pane`'s page steps back or forward, or reloads (the user's ‹ › ↻).
        pub(crate) fn go(&self, pane: PaneId, step: ottospace_core::model::web::WebStep, user: bool) {
            use ottospace_core::model::web::WebStep;
            if user {
                self.by_user(pane, true);
            }
            let Pages::Running(pages) = self else { return };
            let Some(page) = pages.get(&pane) else { return };
            match step {
                WebStep::Back => page.browser.go_back(),
                WebStep::Forward => page.browser.go_forward(),
                WebStep::Reload => page.browser.reload(),
            }
        }

        /// Whether pane `pane`'s page can step back, and forward.
        pub(crate) fn history(&self, pane: PaneId) -> (bool, bool) {
            match self {
                Pages::Running(pages) => pages.get(&pane).map_or((false, false), |page| {
                    (page.browser.can_go_back() != 0, page.browser.can_go_forward() != 0)
                }),
                _ => (false, false),
            }
        }

        /// The profiles made so far (their folders in the browser's, `profile-<name>`), by name.
        pub(crate) fn profiles(&self) -> Vec<String> {
            let Some(root) = ROOT.get() else { return Vec::new() };
            let Ok(dirs) = std::fs::read_dir(root) else { return Vec::new() };
            let mut names: Vec<String> = dirs
                .filter_map(|dir| dir.ok()?.file_name().into_string().ok())
                .filter_map(|folder| folder.strip_prefix("profile-").map(str::to_string))
                .filter_map(|name| ottospace_core::model::web::profile_name(&name).filter(|n| *n == name))
                .collect();
            names.sort();
            names
        }

        /// `cookies` written into profile `profile` (none: the default, CEF's global context),
        /// orca's merge: each over the one of its name, domain and path; a refused one counted and
        /// skipped. Then a cookie of a landed one's name that a request would send with it (another
        /// domain spelling or path over the same host: a shadow) is deleted, never one in a refused
        /// write's slot; the store flushed, and `done` told.
        pub(crate) fn write_cookies(
            &self,
            profile: Option<&str>,
            cookies: Vec<super::CookieOut>,
            done: Box<dyn FnOnce(super::Written)>,
        ) {
            let context = match (self.running(), profile) {
                (false, _) => None,
                (true, Some(name)) => context(name),
                (true, None) => request_context_get_global_context(),
            };
            let Some(manager) = context.and_then(|context| context.cookie_manager(None)) else {
                return done(super::Written { written: 0, refused: cookies.len(), fatal: true });
            };
            // The loop holds one count, so the last callback cannot end the job before it is all asked.
            let job = Rc::new(RefCell::new(CookieJob {
                manager: manager.clone(),
                pending: 1,
                written: 0,
                refused: 0,
                landed: Vec::new(),
                kept: Vec::new(),
                done: Some(done),
            }));
            for out in cookies {
                let cookie = Cookie {
                    name: out.name.as_str().into(),
                    value: out.value.as_str().into(),
                    domain: out.domain.as_deref().unwrap_or_default().into(),
                    path: out.path.as_str().into(),
                    secure: out.secure.into(),
                    httponly: out.http_only.into(),
                    has_expires: out.expires.is_some().into(),
                    expires: Basetime { val: out.expires.map_or(0, chromium_time) },
                    same_site: same_site(out.same_site),
                    ..Default::default()
                };
                let key = (out.name, out.kept_as, out.path);
                job.borrow_mut().pending += 1;
                // Answered by its callback, or else as refused when CEF lets it go (refused at once,
                // or its pipe dropped): never left pending.
                let answer = Rc::new(CookieAnswer { job: job.clone(), key, answered: std::cell::Cell::new(false) });
                let mut callback = CookieSet::new(answer);
                manager.set_cookie(Some(&out.url.as_str().into()), Some(&cookie), Some(&mut callback));
            }
            cookie_settled(&job);
        }

        /// A DevTools method (`Accessibility.getFullAXTree`) on pane `pane`'s page: its result on the
        /// channel. None: no page open there.
        pub(crate) fn devtools(
            &mut self,
            pane: PaneId,
            method: &str,
            params: serde_json::Value,
        ) -> Option<super::Answer> {
            let Pages::Running(pages) = self else { return None };
            let page = pages.get_mut(&pane)?;
            let host = page.browser.host()?;
            // A task's act: a navigation after it is the task's, checked (`Guard::step`).
            // (`userGesture`: a `select` step's choice.)
            if method.starts_with("Input.") || method == "Page.navigate" || params["userGesture"] == true {
                super::use_now(pane);
                let mut frame = page.frame.borrow_mut();
                frame.guard.task_at = Some(std::time::Instant::now());
                frame.guard.users = false;
                if params["type"] == "mousePressed" && params["button"] == "right" {
                    let at = (params["x"].as_f64().unwrap_or_default(), params["y"].as_f64().unwrap_or_default());
                    frame.presses.pressed(at, true);
                }
            }
            if page.tools.is_none() {
                page.tools = host
                    .add_dev_tools_message_observer(Some(&mut Answers::new(Host, Rc::downgrade(&page.frame))))
                    .map(Live::new);
            }
            let id = ASK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let (asker, answer) = std::sync::mpsc::channel();
            ASKED.with_borrow_mut(|asked| {
                page.asked.retain(|id| asked.contains_key(id));
                asked.insert(id, asker)
            });
            page.asked.push(id);
            let message = serde_json::json!({ "id": id, "method": method, "params": params }).to_string();
            if host.send_dev_tools_message(Some(message.as_bytes())) == 0 {
                ASKED.with_borrow_mut(|asked| asked.remove(&id));
                return None;
            }
            Some(answer)
        }

        /// A task's pointer is left on a node of pane `pane`'s page (`on`), or no longer counts.
        pub(crate) fn hover(&self, pane: PaneId, on: bool) {
            let Pages::Running(pages) = self else { return };
            if let Some(page) = pages.get(&pane) {
                page.frame.borrow_mut().hover = on.then_some(false);
            }
        }

        /// Whether the user's pointer ended a task's hover there.
        pub(crate) fn hover_lost(&self, pane: PaneId) -> bool {
            let Pages::Running(pages) = self else { return false };
            pages.get(&pane).is_some_and(|page| page.frame.borrow().hover == Some(true))
        }

        /// Whether pane `pane`'s page left a task's right-click at `at` to the browser's menu, refused.
        pub(crate) fn menu_refused(&self, pane: PaneId, at: (f64, f64)) -> bool {
            let Pages::Running(pages) = self else { return false };
            pages.get(&pane).is_some_and(|page| page.frame.borrow().presses.refused(at))
        }

        /// A task's script goes to pane `pane`'s page now (`sent`), or has just answered: a navigation
        /// after it is the task's, checked, as after its click (`Guard::step`). Answered, one of the
        /// user's already under way stays theirs.
        pub(crate) fn scripted(&self, pane: PaneId, sent: bool) {
            super::use_now(pane);
            let Pages::Running(pages) = self else { return };
            let Some(page) = pages.get(&pane) else { return };
            let guard = &mut page.frame.borrow_mut().guard;
            guard.task_at = Some(std::time::Instant::now());
            if sent {
                (guard.users, guard.scripted) = (false, true);
            }
        }

        /// Whether pane `pane`'s page still shows a local file: the pane's address is the new one as soon as
        /// it is typed, the page only once its server answers.
        pub(crate) fn on_file(&self, pane: PaneId) -> bool {
            let Pages::Running(pages) = self else { return false };
            let main = pages.get(&pane).and_then(|page| page.browser.main_frame());
            main.is_some_and(|main| CefString::from(&main.url()).to_string().starts_with("file:"))
        }

        /// Whether pane `pane`'s page is open.
        pub(crate) fn is_open(&self, pane: PaneId) -> bool {
            matches!(self, Pages::Running(pages) if pages.contains_key(&pane))
        }

        /// Pane `pane`'s page's newest frame (our copy of Chromium's paint, never the screen), and its
        /// paints so far: a recording takes a frame when they move. None while it is Chromium's own
        /// (no copy: reused under the writer) or painted before a web address committed.
        pub(crate) fn latest(&self, pane: PaneId) -> Option<(CVPixelBuffer, u64)> {
            let Pages::Running(pages) = self else { return None };
            let frame = pages.get(&pane)?.frame.borrow();
            let web = frame.web_since.is_some_and(|since| frame.seq > since);
            Some((frame.surface.clone().filter(|_| frame.copied && web)?, frame.seq))
        }

        /// Whether the user's DevTools inspect pane `pane`'s page: they share its one DevTools session.
        pub(crate) fn inspected(&self, pane: PaneId) -> bool {
            let Pages::Running(pages) = self else { return false };
            let Some(id) = pages.get(&pane).map(|page| page.browser.identifier()) else { return false };
            pages.values().any(|page| page.inspects == Some(id))
        }

        /// Each web page's `Network` on while `on` (held: its responses' addresses checked, `came`), its
        /// requests kept while `record` (`Model::web_records`); else off and forgotten. Closing the
        /// user's DevTools turns it off (`LEFT_ON`: they share its one session), so it is turned on
        /// again; never off while they are open.
        pub(crate) fn records(&mut self, panes: Vec<super::Recorded>) {
            let Pages::Running(pages) = self else { return };
            let live: Vec<i32> = pages.values().map(|page| page.browser.identifier()).collect();
            NET.with_borrow_mut(|net| net.retain(|id, _| live.contains(id)));
            for super::Recorded { pane, on, record, bodies } in panes {
                let Pages::Running(pages) = &*self else { return };
                let Some(page) = pages.get(&pane) else { continue };
                let id = page.browser.identifier();
                let inspected = self.inspected(pane);
                // `Page` on while bodies are kept: it says when the page goes to another document
                // (`Net::navigated`). Asked first, before any body is heard.
                // On again as the user's DevTools close (one session: they may have turned it off); left on
                // under them, it only sends events.
                let developed = NET.with_borrow(|net| {
                    net.get(&id).is_some_and(|(net, open, _)| net.developed() && (inspected || !open))
                });
                match (developed, on && bodies.is_some()) {
                    (false, true) => drop(self.devtools(pane, "Page.enable", serde_json::json!({}))),
                    (true, false) if !inspected => drop(self.devtools(pane, "Page.disable", serde_json::json!({}))),
                    _ => {}
                }
                let was = NET.with_borrow_mut(|net| {
                    let (net, open, kept) = net.get_mut(&id)?;
                    if !record {
                        *net = ottospace_core::ax_web::Net::default();
                    }
                    net.develop(bodies);
                    *kept = record;
                    Some(std::mem::replace(open, inspected))
                });
                let method = match (on, was) {
                    (true, None) => {
                        let mut fresh = ottospace_core::ax_web::Net::default();
                        fresh.develop(bodies);
                        NET.with_borrow_mut(|net| net.insert(id, (fresh, inspected, record)));
                        Some("Network.enable")
                    }
                    (true, Some(true)) if !inspected => Some("Network.enable"),
                    (false, Some(_)) => {
                        NET.with_borrow_mut(|net| net.remove(&id));
                        (!inspected).then_some("Network.disable")
                    }
                    _ => None,
                };
                if let Some(method) = method {
                    // `Network.enable`'s: a request's event carries its body (off: ignored).
                    let params = serde_json::json!({ "maxPostDataSize": ottospace_core::ax_web::NET_BODY_SENT });
                    drop(self.devtools(pane, method, params));
                }
            }
        }

        /// The requests pane `pane`'s page made while held (`records`); none while not.
        pub(crate) fn requests(&self, pane: PaneId) -> Option<ottospace_core::ax_web::Net> {
            let Pages::Running(pages) = self else { return None };
            let id = pages.get(&pane)?.browser.identifier();
            NET.with_borrow(|net| net.get(&id).filter(|(_, _, kept)| *kept).map(|(net, _, _)| net.clone()))
        }

        /// From now, pane `pane`'s page's events `hear` names are kept, for `heard`: its browser's id.
        pub(crate) fn listen(&mut self, pane: PaneId, hear: super::Hear) -> Result<i32, &'static str> {
            const NONE: &str = "no page open in this pane: it opens once on show";
            let Pages::Running(pages) = self else { return Err(NONE) };
            let Some(page) = pages.get_mut(&pane).filter(|page| page.inspects.is_none()) else { return Err(NONE) };
            let Some(host) = page.browser.host() else { return Err(NONE) };
            let id = page.browser.identifier();
            if HEARD.with_borrow(|heard| heard.contains_key(&id)) {
                return Err("a read of this page is still on: try again in a moment");
            }
            if page.tools.is_none() {
                page.tools = host
                    .add_dev_tools_message_observer(Some(&mut Answers::new(Host, Rc::downgrade(&page.frame))))
                    .map(Live::new);
            }
            HEARD.with_borrow_mut(|heard| heard.insert(id, (hear, Vec::new())));
            Ok(id)
        }

        /// The events kept since `listen` of browser `browser`, oldest first; none kept after, its page
        /// open or closed.
        pub(crate) fn heard(&self, browser: i32) -> Vec<(String, serde_json::Value)> {
            HEARD.with_borrow_mut(|heard| heard.remove(&browser)).map(|(_, events)| events).unwrap_or_default()
        }

        /// What each web page said of loading from this Mac or the local network since the last look.
        pub(crate) fn take_local(&self) -> Vec<(PaneId, super::LocalSaid)> {
            let Pages::Running(pages) = self else { return Vec::new() };
            let said = |(pane, page): (&PaneId, &Page)| {
                let said = std::mem::take(&mut page.frame.borrow_mut().local_said);
                said.into_iter().map(|said| (*pane, said)).collect::<Vec<_>>()
            };
            pages.iter().flat_map(said).collect()
        }

        /// The user's answer to prompt `id`, or none in time. Chromium keeps Allow and Block for the site in
        /// its profile. Put off, what it kept before stays: Chromium's own dismissal would, after three,
        /// stop asking for a week.
        pub(crate) fn local_answer(&self, pane: PaneId, id: u64, answer: LocalAnswer) {
            let Pages::Running(pages) = self else { return };
            let Some(page) = pages.get(&pane) else { return };
            let mut frame = page.frame.borrow_mut();
            let Some(at) = frame.prompts.iter().position(|(of, ..)| *of == id) else { return };
            let (_, site, callback) = frame.prompts.remove(at);
            // Chromium calls back into the frame as it is answered.
            drop(frame);
            let kept = local_settings(&page.browser, &site);
            callback.cont(match answer {
                LocalAnswer::Allow => PermissionRequestResult::ACCEPT,
                LocalAnswer::Block | LocalAnswer::NotNow => PermissionRequestResult::DENY,
            });
            if answer == LocalAnswer::NotNow {
                local_put(&page.browser, &site, kept);
            }
            local_read_all(pages);
        }

        /// The page's site asks again (its ⋯).
        pub(crate) fn local_forget(&self, pane: PaneId) {
            let Pages::Running(pages) = self else { return };
            let Some(page) = pages.get(&pane) else { return };
            if let Some(site) = page_site(page) {
                let none = LOCAL_KEPT.map(|kind| (kind, ContentSettingValues::DEFAULT));
                local_put(&page.browser, &site, none.to_vec());
            }
            local_read_all(pages);
        }

        /// Where each page went since the last look.
        pub(crate) fn take_went(&mut self) -> Vec<(PaneId, String)> {
            let Pages::Running(pages) = self else { return Vec::new() };
            let went: Vec<(PaneId, String)> = pages
                .iter()
                .filter(|(_, page)| page.inspects.is_none())
                .filter_map(|(pane, page)| Some((*pane, page.frame.borrow_mut().went.take()?)))
                .collect();
            // Another site may have an answer kept.
            for page in went.iter().filter_map(|(pane, _)| pages.get(pane)).filter(|page| page.local.is_none()) {
                local_read(page);
            }
            went
        }

        /// Files dropped on pane `pane` at `at` in the window (none: its middle), to its page as a
        /// drop: the user's own drag from Finder (a test's `compose_drop`).
        pub(crate) fn drop_files(&self, pane: PaneId, at: Option<Point<Pixels>>, paths: &[std::path::PathBuf]) {
            super::use_now(pane);
            let Pages::Running(pages) = self else { return };
            let Some((page, host)) = pages.get(&pane).and_then(|page| Some((page, page.browser.host()?))) else {
                return;
            };
            let Some(mut data) = drag_data_create() else { return };
            for path in paths {
                let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                data.add_file(Some(&path.to_string_lossy().as_ref().into()), Some(&name.as_str().into()));
            }
            let (x, y) = {
                let frame = page.frame.borrow();
                match at {
                    Some(at) => {
                        let at = at - frame.origin;
                        (f32::from(at.x) as i32, f32::from(at.y) as i32)
                    }
                    None => (frame.size.0 / 2, frame.size.1 / 2),
                }
            };
            let event = MouseEvent { x, y, modifiers: 0 };
            let every = DragOperationsMask::from(sys::cef_drag_operations_mask_t::DRAG_OPERATION_EVERY);
            host.drag_target_drag_enter(Some(&mut data), Some(&event), every);
            host.drag_target_drag_over(Some(&event), every);
            host.drag_target_drop(Some(&event));
        }

        /// A key pressed while pane `pane` has the keyboard, to its page: its press (`held`: a
        /// repeat), then the text it types. False: no such key.
        pub(crate) fn key(&self, pane: PaneId, key: &Keystroke, held: bool) -> bool {
            self.by_user(pane, false);
            // Esc during the page's drag: the drag ends, as a system drag's does.
            if key.key == "escape"
                && let Pages::Running(pages) = self
                && let Some(page) = pages.get(&pane).filter(|page| page.frame.borrow().drag.is_some())
                && let Some(host) = page.browser.host()
            {
                cancel_drag(&page.frame, &host);
                return true;
            }
            let Some((host, event)) = self.key_event(pane, key) else { return false };
            if let Pages::Running(pages) = self
                && let Some(page) = pages.get(&pane)
            {
                page.frame.borrow_mut().clicked = None;
                // Not while another version loads under the last picture, as a click.
                if key.key == "enter" && !held && !key.modifiers.modified() && !page.frame.borrow().held {
                    self.applet_click(pane, None, false);
                }
            }
            let repeat = if held { sys::cef_event_flags_t::EVENTFLAG_IS_REPEAT.0 } else { 0 };
            let press = KeyEvent {
                type_: KeyEventType::from(sys::cef_key_event_type_t::KEYEVENT_RAWKEYDOWN),
                modifiers: event.modifiers | repeat,
                ..event.clone()
            };
            host.send_key_event(Some(&press));
            if ottospace_core::keys::web_key(&key.key, key.key_char.as_deref()).is_some_and(|web| web.text) {
                let text = KeyEvent { type_: KeyEventType::from(sys::cef_key_event_type_t::KEYEVENT_CHAR), ..press };
                host.send_key_event(Some(&text));
            }
            true
        }

        /// The pointer's shape over pane `pane`'s page, as the page asks.
        pub(crate) fn cursor(&self, pane: PaneId) -> gpui::CursorStyle {
            match self {
                Pages::Running(pages) => {
                    pages.get(&pane).map_or(gpui::CursorStyle::Arrow, |page| page.frame.borrow().cursor)
                }
                _ => gpui::CursorStyle::Arrow,
            }
        }

        /// An Edit menu command to pane `pane`'s page, in its focused frame. A test run's page
        /// never copies, cuts or pastes: Chromium would use the user's clipboard.
        pub(crate) fn edit(&self, pane: PaneId, edit: WebEdit) {
            super::use_now(pane);
            let Pages::Running(pages) = self else { return };
            let Some(frame) = pages.get(&pane).and_then(|page| page.browser.focused_frame()) else { return };
            let test = std::env::var_os("OTTOSPACE_E2E").is_some();
            match edit {
                WebEdit::Copy if !test => frame.copy(),
                WebEdit::Cut if !test => frame.cut(),
                WebEdit::Paste if !test => frame.paste(),
                WebEdit::SelectAll => frame.select_all(),
                WebEdit::Undo => frame.undo(),
                WebEdit::Redo => frame.redo(),
                _ => {}
            }
        }

        /// A key let go while pane `pane` has the keyboard, to its page.
        pub(crate) fn key_up(&self, pane: PaneId, key: &Keystroke) {
            if let Some((host, event)) = self.key_event(pane, key) {
                host.send_key_event(Some(&event));
            }
        }

        /// Pane `pane`'s page and `key` as its release, AppKit's (`keys::web_key`).
        fn key_event(&self, pane: PaneId, key: &Keystroke) -> Option<(BrowserHost, KeyEvent)> {
            let Pages::Running(pages) = self else { return None };
            let host = pages.get(&pane)?.browser.host()?;
            let web = ottospace_core::keys::web_key(&key.key, key.key_char.as_deref())?;
            let event = KeyEvent {
                size: std::mem::size_of::<sys::cef_key_event_t>(),
                type_: KeyEventType::from(sys::cef_key_event_type_t::KEYEVENT_KEYUP),
                modifiers: flags(key.modifiers),
                native_key_code: web.code.into(),
                character: web.character,
                unmodified_character: web.unmodified,
                ..Default::default()
            };
            Some((host, event))
        }

        /// Pane `pane`'s page of `url`; it follows the pane's size.
        pub(crate) fn body(&self, pane: PaneId, url: &str) -> AnyElement {
            let pages = match self {
                Pages::Idle => return unavailable("Chromium starts with the app: restart Taloplex", url),
                Pages::Off(why) => return unavailable(why, url),
                Pages::Running(pages) => pages,
            };
            let Some(page) = pages.get(&pane) else {
                // No address yet: an empty page while one is typed.
                if url.is_empty() {
                    return div().size_full().into_any_element();
                }
                return unavailable("Chromium did not open the page", url);
            };
            draw(page)
        }
    }

    /// `page`'s newest frame; it follows its place's size.
    fn draw(page: &Page) -> AnyElement {
        drawn(page, true)
    }

    /// `page` following its place's size; its newest frame `painted`, or none.
    fn drawn(page: &Page, painted: bool) -> AnyElement {
        let (frame, host) = (page.frame.clone(), page.browser.host().map(Live::new));
        let surface_now = {
            let frame = page.frame.borrow();
            frame.surface.clone().filter(|_| painted).map(|buffer| (buffer, frame.painted_scale))
        };
        let popup =
            page.frame.borrow().popup.clone().and_then(|(rect, buffer)| Some((rect, buffer?))).filter(|_| painted);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            // Tracks the pane's size and scale: a change and Chromium asks `view_rect` again.
            .child(
                canvas(
                    move |bounds, window, _| {
                        let size = (f32::from(bounds.size.width) as i32, f32::from(bounds.size.height) as i32);
                        {
                            let mut frame = frame.borrow_mut();
                            frame.origin = bounds.origin;
                            frame.view = ns_view(window);
                        }
                        let scale = window.scale_factor();
                        // The conversation's page off show (the drawer sliding out) keeps its size:
                        // a reopen then shows its last frame at once, not a repaint.
                        let hidden = |page: &Page| Rc::ptr_eq(&page.frame, &frame) && page.hidden;
                        if frame.borrow().chat && CHAT.with_borrow(|chat| chat.values().any(hidden)) {
                            return;
                        }
                        SCALE.set(scale);
                        let changed = {
                            let mut frame = frame.borrow_mut();
                            let changed = (frame.size, frame.scale) != (size, scale);
                            (frame.size, frame.scale, frame.laid) = (size, scale, true);
                            if changed {
                                frame.asks = 0;
                            }
                            changed
                        };
                        // Not while borrowed: Chromium asks `view_rect` and `screen_info` at once.
                        if changed && let Some(host) = &host {
                            resync(host);
                            // The conversation's page lays out again on a frame of the app's (`pace`).
                            if frame.borrow().chat {
                                begin_on(&frame, host);
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            )
            .when_some(surface_now, |d, (buffer, scale)| {
                d.child(
                    canvas(|_, _, _| {}, move |place, _, window, _| paint(place, buffer, scale, window))
                        .absolute()
                        .inset_0(),
                )
            })
            // A `<select>`'s list over the page, where Chromium placed it. Its clicks reach it
            // through the page's: Chromium knows where it is.
            .when_some(popup, |d, (rect, buffer)| {
                let (x, y, w, h) = (rect.x as f32, rect.y as f32, rect.width as f32, rect.height as f32);
                d.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(w))
                        .h(px(h))
                        .child(surface(buffer).size_full().object_fit(ObjectFit::Fill)),
                )
            })
            .into_any_element()
    }

    /// A page's picture in its place, never stretched (`picture_size`): one of an older size on the
    /// page's own ground until Chromium paints the new one.
    fn paint(place: gpui::Bounds<Pixels>, buffer: CVPixelBuffer, scale: f32, window: &mut gpui::Window) {
        let points = (f32::from(place.size.width), f32::from(place.size.height));
        let picture = (buffer.get_width(), buffer.get_height());
        let (w, h) = ottospace_core::model::web::picture_size(points, picture, scale);
        if (w < points.0 || h < points.1)
            && let Some(ground) = ground(&buffer)
        {
            // Beside it and below it alone: a see-through page keeps what is under it.
            let below = gpui::size(px(w.min(points.0)), px((points.1 - h).max(0.)));
            let beside = gpui::size(px((points.0 - w).max(0.)), place.size.height);
            window.paint_quad(gpui::fill(gpui::Bounds::new(place.origin + gpui::point(px(0.), px(h)), below), ground));
            window.paint_quad(gpui::fill(gpui::Bounds::new(place.origin + gpui::point(px(w), px(0.)), beside), ground));
        }
        window.paint_surface(gpui::Bounds::new(place.origin, gpui::size(px(w), px(h))), buffer);
    }

    /// The page's ground: its picture's bottom left pixel, clear of its scrollbar.
    fn ground(buffer: &CVPixelBuffer) -> Option<gpui::Rgba> {
        use core_video::pixel_buffer::kCVPixelBufferLock_ReadOnly as READ;
        let last = buffer.get_height().checked_sub(1)?;
        if buffer.lock_base_address(READ) != 0 {
            return None;
        }
        // SAFETY: locked; the first pixel (BGRA) of the last row.
        let pixel = unsafe {
            let base = buffer.get_base_address().cast::<u8>();
            (!base.is_null()).then(|| base.add(last * buffer.get_bytes_per_row()).cast::<[u8; 4]>().read_unaligned())
        };
        buffer.unlock_base_address(READ);
        let [b, g, r, a] = pixel?.map(|v| f32::from(v) / 255.);
        // Its colours are multiplied by its alpha.
        let whole = |v: f32| if a > 0. { v / a } else { 0. };
        Some(gpui::Rgba { r: whole(r), g: whole(g), b: whole(b), a })
    }

    /// The main run loop's timer that does Chromium's work, made once Chromium started.
    static TIMER: std::sync::atomic::AtomicPtr<std::ffi::c_void> =
        std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

    /// Chromium's work when it asks (`schedule`), and ~30 times a second at least (as CEF's own
    /// sample's pump), from a main run loop timer: outside GPUI's updates. The work runs AppKit's
    /// events; inside an update GPUI could not take them and dropped them (every key). Default
    /// mode: not inside a menu's or a modal's loop, nor a live resize's.
    fn pump() {
        use core_foundation::{base::TCFType, date::CFDate, runloop::*};
        // Never inside itself: CoreFoundation does not fire a timer while its callout runs.
        extern "C" fn work(timer: CFRunLoopTimerRef, _: *mut std::ffi::c_void) {
            PUMPING.set(true);
            crate::freeze::stamp(&crate::freeze::PAGE_PUMP);
            do_message_loop_work();
            PUMPING.set(false);
            // A quit held: once every browser closed (or its time is up), Chromium shuts down,
            // here, outside GPUI's updates, and the quit goes on.
            let Some(until) = QUIT.get() else { return };
            let closed = BROWSERS.with_borrow(Vec::is_empty);
            if closed || std::time::Instant::now() >= until {
                TIMER.store(std::ptr::null_mut(), std::sync::atomic::Ordering::Release);
                // SAFETY: this timer, live (never released: `pump`).
                unsafe { CFRunLoopTimerInvalidate(timer) };
                // A page not closed in time (one still loading): no shutdown, which would wait on it
                // up to Chromium's own watchdog (10 s), then kill the app. Its helpers end with the app.
                if closed {
                    // The profiles' contexts let go while Chromium runs.
                    drop(CONTEXTS.take());
                    drop(DESKS.take());
                    // Its work run out first (as CEF's sample's external pump does: ten turns, 50 ms
                    // apart): shut down with work still posted, Chromium waited for its watchdog.
                    for _ in 0..10 {
                        do_message_loop_work();
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    // It waits up to 10 s for its network process, then may end the app: ottospace's own quit first.
                    if let Some(work) = BEFORE_SHUTDOWN.take() {
                        work();
                    }
                    // Not in view for that wait. After the work: until then the Curtain brings its window back.
                    ottospace_mac::quit::off_screen();
                    shutdown();
                }
                // Kept from here on, as the pages' are (`Live`): a release could reach freed state.
                std::mem::forget(BROWSERS.take());
                SHUT.set(true);
                ottospace_mac::quit::let_go();
            }
        }
        let timer = CFRunLoopTimer::new(CFDate::now().abs_time(), 1. / 30., 0, 0, work, std::ptr::null_mut());
        // SAFETY: a constant of CoreFoundation's.
        CFRunLoop::get_main().add_timer(&timer, unsafe { kCFRunLoopDefaultMode });
        TIMER.store(timer.as_concrete_TypeRef().cast(), std::sync::atomic::Ordering::Release);
        // Never released: another thread may still move it as it is invalidated (`schedule`).
        std::mem::forget(timer);
    }

    /// `work` runs once every page closed, outside GPUI's updates, before Chromium shuts down.
    pub(crate) fn before_shutdown(work: impl FnOnce() + 'static) {
        BEFORE_SHUTDOWN.set(Some(Box::new(work)));
    }

    /// Asked as the app quits (`ottospace_mac::quit::hold`): every browser closes, and the quit
    /// waits (a second at most) for the timer to shut Chromium down. Not inside GPUI's quit,
    /// which holds the app: Chromium's work there runs GPUI's queued tasks, and they panic.
    fn quitting() -> ottospace_mac::quit::Answer {
        use core_foundation::{runloop::*, string::CFString};
        use ottospace_mac::quit::Answer;
        let timer = TIMER.load(std::sync::atomic::Ordering::Acquire);
        if timer.is_null() {
            return Answer::Now;
        }
        // From inside Chromium's work (its loop ran the quit): held here, the timer that lets it
        // go could not fire again until this returned.
        if PUMPING.get() {
            return Answer::Again;
        }
        if QUIT.get().is_none() {
            QUIT.set(Some(std::time::Instant::now() + std::time::Duration::from_secs(1)));
            for browser in BROWSERS.with_borrow(Clone::clone) {
                if let Some(host) = browser.host() {
                    host.close_browser(1);
                }
            }
            // While the quit is held AppKit runs its loop in the modal panel mode.
            let mode = CFString::from_static_string("NSModalPanelRunLoopMode");
            // SAFETY: the timer is live (never released); main thread.
            unsafe {
                CFRunLoopAddTimer(CFRunLoop::get_main().as_concrete_TypeRef(), timer.cast(), mode.as_concrete_TypeRef())
            };
            schedule(0);
        }
        Answer::Later
    }

    /// The timer fires in `delay_ms` (none: at once), if that is sooner than it would: an ask
    /// never puts off another's. From any thread.
    fn schedule(delay_ms: i64) {
        use core_foundation::{
            date::CFDate,
            runloop::{CFRunLoopTimerGetNextFireDate, CFRunLoopTimerSetNextFireDate},
        };
        let timer = TIMER.load(std::sync::atomic::Ordering::Acquire);
        if timer.is_null() {
            return; // Before it started: its first firing is at once.
        }
        // Its read and its move as one: two threads' asks must not cross.
        static MOVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _moving = MOVING.lock();
        let now = CFDate::now().abs_time();
        let at = now + delay_ms.max(0) as f64 / 1000.;
        // SAFETY: the run loop holds the timer for the app's life.
        unsafe {
            let next = CFRunLoopTimerGetNextFireDate(timer.cast());
            // A date past: the timer is firing now (Chromium asks from inside its work), and
            // CoreFoundation keeps a date set then.
            if at < next || next <= now {
                CFRunLoopTimerSetNextFireDate(timer.cast(), at);
            }
        }
    }

    /// The `NSView` of `window`, or null.
    fn ns_view(window: &gpui::Window) -> *mut std::ffi::c_void {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::AppKit(appkit)) => appkit.ns_view.as_ptr(),
            _ => std::ptr::null_mut(),
        }
    }

    /// The pointer while a page's drag is in flight: its moves are the drag's over the page, its
    /// leaving the pane leaves it, and its release drops it (on the page, if over it) and ends it.
    fn drag(frame: &RefCell<Frame>, host: &BrowserHost, pointer: Pointer, event: &MouseEvent) {
        // Taken out of the frame before Chromium is called: it may call back (`update_drag_cursor`).
        let Some((data, allowed, now, inside)) =
            frame.borrow().drag.as_ref().map(|d| (Clone::clone(&*d.data), d.allowed, d.now, d.inside))
        else {
            return;
        };
        let set_inside = |inside| {
            if let Some(drag) = frame.borrow_mut().drag.as_mut() {
                drag.inside = inside;
            }
        };
        match pointer {
            // No button held: its release was missed (the pane hidden, a picture annotated, the
            // window left meanwhile): the drag ends, dropping nothing.
            Pointer::Move(None) => cancel_drag(frame, host),
            Pointer::Move(Some(_)) => {
                if !inside {
                    set_inside(true);
                    let mut data = data;
                    host.drag_target_drag_enter(Some(&mut data), Some(event), allowed);
                }
                host.drag_target_drag_over(Some(event), allowed);
            }
            Pointer::Leave if inside => {
                set_inside(false);
                host.drag_target_drag_leave();
            }
            // Its own button's release: another's (a right click meanwhile) does not drop it.
            Pointer::Release { button: MouseButton::Left, .. } => {
                frame.borrow_mut().drag = None;
                let none = DragOperationsMask::from(sys::cef_drag_operations_mask_t::DRAG_OPERATION_NONE);
                let done = if inside {
                    host.drag_target_drop(Some(event));
                    now
                } else {
                    none
                };
                host.drag_source_ended_at(event.x, event.y, done);
                host.drag_source_system_drag_ended();
            }
            _ => {}
        }
    }

    /// A page's drag ends without a drop: Esc, or its release missed.
    fn cancel_drag(frame: &RefCell<Frame>, host: &BrowserHost) {
        let Some(drag) = frame.borrow_mut().drag.take() else { return };
        if drag.inside {
            host.drag_target_drag_leave();
        }
        let none = DragOperationsMask::from(sys::cef_drag_operations_mask_t::DRAG_OPERATION_NONE);
        host.drag_source_ended_at(0, 0, none);
        host.drag_source_system_drag_ended();
    }

    /// Chromium's flags for the keys held, e.g. ⇧ → `EVENTFLAG_SHIFT_DOWN`.
    fn flags(modifiers: Modifiers) -> u32 {
        use sys::cef_event_flags_t as F;
        [
            (modifiers.shift, F::EVENTFLAG_SHIFT_DOWN),
            (modifiers.control, F::EVENTFLAG_CONTROL_DOWN),
            (modifiers.alt, F::EVENTFLAG_ALT_DOWN),
            (modifiers.platform, F::EVENTFLAG_COMMAND_DOWN),
        ]
        .into_iter()
        .filter(|(held, _)| *held)
        .fold(0, |all, (_, flag)| all | flag.0)
    }

    /// Chromium's flag for a button held through a move.
    fn button_flag(button: MouseButton) -> u32 {
        use sys::cef_event_flags_t as F;
        match button {
            MouseButton::Right => F::EVENTFLAG_RIGHT_MOUSE_BUTTON.0,
            MouseButton::Middle => F::EVENTFLAG_MIDDLE_MOUSE_BUTTON.0,
            _ => F::EVENTFLAG_LEFT_MOUSE_BUTTON.0,
        }
    }

    /// A browser for `url`, offscreen, its frames as GPU surfaces.
    /// The browser's folder (`<home>/web`): each profile's is `profile-<name>` in it.
    static ROOT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

    thread_local! {
        /// Each profile's request context (its cookies and storage), made once.
        static CONTEXTS: RefCell<HashMap<String, Live<RequestContext>>> = RefCell::new(HashMap::new());
        /// The context of ottospace's own pages, in memory, made once.
        static LOCAL: RefCell<Option<Shutting>> = const { RefCell::new(None) };
        /// The sealed pages' (`Page::Sealed`), apart from it, its network shut whole.
        static SEALED: RefCell<Option<Shutting>> = const { RefCell::new(None) };
        /// Each open desktop's, by its page's address: in memory, reaching its own port alone.
        static DESKS: RefCell<HashMap<String, Shutting>> = RefCell::new(HashMap::new());
        /// The conversation pages (`chat_page`), by where each is drawn: the shown conversation's,
        /// opened warm with the flag on, and one for each other conversation pane on show.
        static CHAT: RefCell<HashMap<ChatHost, Page>> = RefCell::new(HashMap::new());
        /// Where the next conversation page opened stands for a lost one (`chat_again`).
        static AGAIN: RefCell<std::collections::HashSet<ChatHost>> = RefCell::new(Default::default());
    }

    /// One import's writes on their way (`Pages::write_cookies`), on the main thread.
    struct CookieJob {
        manager: CookieManager,
        /// Writes asked and not answered, and the asking loop's own one.
        pending: usize,
        written: usize,
        refused: usize,
        /// Each landed cookie's name, domain as kept, and path; and each refused one's, whose
        /// slot keeps the profile's own cookie.
        landed: Vec<(String, String, String)>,
        kept: Vec<(String, String, String)>,
        done: Option<Box<dyn FnOnce(super::Written)>>,
    }

    type Job = Rc<RefCell<CookieJob>>;

    /// Seconds since 1970 as Chromium's time: microseconds since 1601.
    fn chromium_time(secs: u64) -> i64 {
        ((secs + crate::cookie_import::EPOCH_1601) * 1_000_000) as i64
    }

    fn same_site(same_site: ottospace_core::cookie_import::SameSite) -> CookieSameSite {
        use ottospace_core::cookie_import::SameSite;
        match same_site {
            SameSite::Unspecified => CookieSameSite::UNSPECIFIED,
            SameSite::None => CookieSameSite::NO_RESTRICTION,
            SameSite::Lax => CookieSameSite::LAX_MODE,
            SameSite::Strict => CookieSameSite::STRICT_MODE,
        }
    }

    /// One write's answer, given once: by its callback, or as refused when the last hold on it goes.
    struct CookieAnswer {
        job: Job,
        key: (String, String, String),
        answered: std::cell::Cell<bool>,
    }

    impl CookieAnswer {
        fn give(&self, landed: bool) {
            if self.answered.replace(true) {
                return;
            }
            {
                let mut job = self.job.borrow_mut();
                if landed {
                    job.written += 1;
                    job.landed.push(self.key.clone());
                } else {
                    job.refused += 1;
                    job.kept.push(self.key.clone());
                }
            }
            cookie_settled(&self.job);
        }
    }

    impl Drop for CookieAnswer {
        fn drop(&mut self) {
            self.give(false);
        }
    }

    wrap_set_cookie_callback! {
        struct CookieSet { answer: Rc<CookieAnswer> }

        impl SetCookieCallback {
            fn on_complete(&self, success: ::std::os::raw::c_int) {
                self.answer.give(success == 1);
            }
        }
    }

    /// One write answered (or the loop done): at the last, the shadows go.
    fn cookie_settled(job: &Job) {
        let last = {
            let mut job = job.borrow_mut();
            job.pending -= 1;
            job.pending == 0
        };
        if !last {
            return;
        }
        let manager = job.borrow().manager.clone();
        let mut visitor = CookieShadows::new(job.clone(), Rc::new(CookieEnd(job.clone())));
        // The visitor is let go when the visit ends, or at once if there is none: `CookieEnd` then ends the job.
        manager.visit_all_cookies(Some(&mut visitor));
    }

    wrap_cookie_visitor! {
        struct CookieShadows { job: Job, end: Rc<CookieEnd> }

        impl CookieVisitor {
            fn visit(
                &self,
                cookie: Option<&Cookie>,
                _count: ::std::os::raw::c_int,
                _total: ::std::os::raw::c_int,
                delete_cookie: Option<&mut ::std::os::raw::c_int>,
            ) -> ::std::os::raw::c_int {
                let (Some(cookie), Some(delete)) = (cookie, delete_cookie) else { return 1 };
                let key = (cookie.name.to_string(), cookie.domain.to_string(), cookie.path.to_string());
                let job = self.job.borrow();
                let shadows = job.landed.iter().any(|landed| landed.0 == key.0 && crate::cookie_import::overlap(landed, &key));
                if shadows && !job.landed.contains(&key) && !job.kept.contains(&key) {
                    *delete = 1;
                }
                1
            }
        }
    }

    /// The job's end, when the last visitor holding it is let go: the store flushed, `done` told.
    struct CookieEnd(Job);

    impl Drop for CookieEnd {
        fn drop(&mut self) {
            let (done, written) = {
                let mut job = self.0.borrow_mut();
                job.manager.flush_store(None);
                (job.done.take(), super::Written { written: job.written, refused: job.refused, fatal: false })
            };
            if let Some(done) = done {
                done(written);
            }
            super::PAINTED.ring();
        }
    }

    /// Whether profiles keep session cookies over a quit, as `Pages::start` was told.
    static PERSIST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// Profile `name`'s request context: its own folder (`profile-<name>`), made at first use.
    fn context(name: &str) -> Option<RequestContext> {
        if let Some(found) = CONTEXTS.with_borrow(|all| all.get(name).map(|c| Clone::clone(&**c))) {
            return Some(found);
        }
        // A folder right in the browser's: a profile further down is kept in memory alone.
        let path = ROOT.get()?.join(format!("profile-{name}"));
        let settings = RequestContextSettings {
            size: std::mem::size_of::<sys::cef_request_context_settings_t>(),
            cache_path: path.to_string_lossy().as_ref().into(),
            persist_session_cookies: PERSIST.load(std::sync::atomic::Ordering::Relaxed).into(),
            ..Default::default()
        };
        let made = request_context_create_context(Some(&settings), Some(&mut Ready::new(Host, None)))?;
        CONTEXTS.with_borrow_mut(|all| all.insert(name.to_string(), Live::new(Clone::clone(&made))));
        Some(made)
    }

    /// A page of ottospace's own, of `url` alone (`super::local_allows`), in a context of its own kept
    /// in memory: no logins, no cookies of any web page, nothing written. Its file is read here, once
    /// (not through a symlink), and served from memory (`Served`).
    fn open_local(path: &std::path::Path, page: &super::OurPage) -> Option<Page> {
        let context = match page {
            super::OurPage::Sealed { .. } => served_context(&SEALED, ""),
            _ => local_context(),
        }?;
        let steps = matches!(page, super::OurPage::Steps { .. });
        let bytes = match steps {
            true => crate::audit::read_steps(path)?,
            false => crate::collect::read_plain(path, super::MAX_PAGE)?,
        };
        let n = crate::collect::random_hex(8).ok()?;
        let url = super::opened_url(page, path, &n);
        let images = steps || matches!(page, super::OurPage::File { .. });
        // A routine's report in its stylesheet: clear, over its pane's ground, as the conversation.
        // Its background cleared by a sheet before its own (in its head: after `</html>` it would be
        // the body's last child).
        let mark = ottospace_core::routines::REPORT_MARK.as_bytes();
        let sheet = bytes
            .windows(mark.len())
            .position(|w| w == mark)
            .and_then(|at| bytes[..at].windows(6).rposition(|w| w.eq_ignore_ascii_case(b"<style")));
        // An app too: no white before its first paint.
        let clear = sheet.is_some() || steps || super::is_app(&url);
        let bytes =
            Bytes { own: bytes.into(), sheet, steps, load: None, doc: n + &crate::collect::random_hex(16).ok()? };
        SERVED.lock().ok()?.get_or_insert_default().insert(url.clone(), bytes);
        open_in(&url, Some(context), None, Opened::Local(url.clone(), images, clear))
    }

    /// A page of ours of `url`, in `open_local`'s context; `chat`: the conversation's (its console's marked lines are its messages).
    fn open_ours(url: &str, chat: bool) -> Option<Page> {
        let context = local_context()?;
        let opened = if chat { Opened::Chat(url.to_string()) } else { Opened::Local(url.to_string(), false, false) };
        open_in(url, Some(context), None, opened)
    }

    /// A context, and whether its network is shut (`shut`): no page opens in it before.
    type Shutting = (Live<RequestContext>, std::sync::Arc<std::sync::atomic::AtomicBool>);

    /// A context in memory whose network is shut but for `but`.
    fn shut_context(but: String) -> Option<Shutting> {
        let done = std::sync::Arc::<std::sync::atomic::AtomicBool>::default();
        let settings = RequestContextSettings {
            size: std::mem::size_of::<sys::cef_request_context_settings_t>(),
            ..Default::default()
        };
        let mut ready = Ready::new(Host, Some((but, done.clone())));
        Some((Live::new(request_context_create_context(Some(&settings), Some(&mut ready))?), done))
    }

    /// `context`, once its network is shut (`Ready` rings then; the caller tries again at the next draw).
    fn once_shut((context, shut): &Shutting) -> Option<RequestContext> {
        shut.load(std::sync::atomic::Ordering::Relaxed).then(|| Clone::clone(&**context))
    }

    /// A desktop's page (`Page::Desktop`), in a context of its own; None until its network is shut but for it.
    fn open_desk(url: &str) -> Option<Page> {
        let (_, port) = super::desk_base(url)?;
        if !DESKS.with_borrow(|all| all.contains_key(url)) {
            let made = shut_context(format!("127.0.0.1:{port}"))?;
            DESKS.with_borrow_mut(|all| all.insert(url.to_string(), made));
        }
        let context = DESKS.with_borrow(|all| all.get(url).and_then(once_shut))?;
        open_in(url, Some(context), None, Opened::Desktop(url.to_string()))
    }

    /// Our pages' context, made once; None until its network is shut.
    fn local_context() -> Option<RequestContext> {
        served_context(&LOCAL, "https://*:443")
    }

    /// `kept`'s context, made once, serving our pages (`Served`), its network shut but for `but`; None until it is.
    fn served_context(
        kept: &'static std::thread::LocalKey<RefCell<Option<Shutting>>>,
        but: &str,
    ) -> Option<RequestContext> {
        if kept.with_borrow(Option::is_none) {
            let made = shut_context(but.into())?;
            made.0.register_scheme_handler_factory(Some(&"ottospace".into()), None, Some(&mut Served::new()));
            kept.set(Some(made));
        }
        kept.with_borrow(|made| made.as_ref().and_then(once_shut))
    }

    /// What a page is opened as.
    enum Opened {
        /// A web page; `true`: a DevTools pane's, whose links open nothing.
        Web(bool),
        /// A page of ours, loading its URL alone; then: images beside it (`beside_image`), drawn clear (`REPORT_MARK`).
        Local(String, bool, bool),
        /// The conversation's page: a page of ours that speaks to the app.
        Chat(String),
        /// A machine's desktop: what is under its address alone.
        Desktop(String),
    }

    /// A page of `url`; `tools`: a DevTools pane's, whose links open nothing.
    fn open(url: &str, profile: Option<&str>, tools: bool) -> Option<Page> {
        // A profile's own context, or no page: never the default one's logins under its name.
        let context = match profile {
            Some(name) => Some(context(name)?),
            None => None,
        };
        open_in(url, context, profile, Opened::Web(tools))
    }

    fn open_in(url: &str, mut context: Option<RequestContext>, profile: Option<&str>, opened: Opened) -> Option<Page> {
        // Quitting: no new page.
        if QUIT.get().is_some() {
            return None;
        }
        let desk = matches!(opened, Opened::Desktop(_));
        let (tools, local, chat, clear) = match opened {
            Opened::Desktop(url) => (false, Some((url, false)), false, false),
            Opened::Web(tools) => (tools, None, false, false),
            Opened::Local(url, images, clear) => (false, Some((url, images)), false, clear),
            Opened::Chat(url) => (false, Some((url, false)), true, true),
        };
        let frame = Rc::new(RefCell::new(Frame {
            asked: Some(url.to_string()),
            size: (800, 600),
            origin: Point::default(),
            wheel: (0., 0.),
            cursor: gpui::CursorStyle::Arrow,
            view: std::ptr::null_mut(),
            popup: None,
            drag: None,
            went: None,
            prompts: Vec::new(),
            local_said: Vec::new(),
            posted: Vec::new(),
            painted: None,
            scale: SCALE.get(),
            surface: None,
            painted_scale: 0.,
            skipped: 0,
            seq: 0,
            copied: false,
            web_since: None,
            behind: false,
            off_show: false,
            chat,
            train: 0,
            moving: false,
            begun: None,
            sent: None,
            waiting: None,
            asks: 0,
            awaited: false,
            alive: None,
            again: false,
            mute: false,
            laid: false,
            stopped: None,
            held: false,
            hover: None,
            presses: Default::default(),
            clicked: None,
            pressed: None,
            began: false,
            turn: 0,
            loads: false,
            guard: Guard {
                fresh: true,
                cleared: Some(url.to_string()),
                file: url.starts_with("file:").then(|| url.to_string()),
                ..Guard::default()
            },
        }));
        // The conversation's page begins a frame when the app says (`pace`): at once after a change,
        // not at Chromium's next tick, which stops while nothing moves and takes a refresh to start.
        let window_info = WindowInfo {
            windowless_rendering_enabled: 1,
            shared_texture_enabled: 1,
            external_begin_frame_enabled: chat.into(),
            ..Default::default()
        };
        // Off-screen, an unset colour is a transparent canvas: a page with no background of its own
        // (a report's `color:#222` alone) drew on the pane's dark. White, as a browser's; the chat's and a marked report's stay clear.
        let background_color = if clear { 0 } else { 0xFFFF_FFFF };
        let settings = BrowserSettings { windowless_frame_rate: 60, background_color, ..Default::default() };
        let painter = Painter { frame: frame.clone() };
        let app = local.as_ref().is_some_and(|(url, _)| super::is_app(url));
        let steps = local.as_ref().is_some_and(|(url, _)| is_steps(url));
        let shut = app || desk || local.as_ref().is_some_and(|(url, _)| super::is_sealed(url));
        let checked = frame.borrow().guard.checked.clone();
        let mut client = PageClient::new(
            PainterHandler::new(painter.clone()),
            Lives::new(Host, tools, local.is_some(), shut),
            Shapes::new(painter.clone(), chat, app || steps),
            Menus::new(painter.clone()),
            Keys::new(Host),
            Files::new(painter.clone()),
            Some(match local.clone() {
                Some((url, images)) => Local::new(url, !chat && !shut, images, desk, painter.clone()),
                None => Certs::new(painter.clone(), checked),
            }),
            Permissions::new(painter, local.is_none() && !tools),
        );
        // A page of ours is marked for its renderer: no WebRTC in it (`web_scheme::OURS`).
        // Unmarked, its renderer would leave WebRTC in: no page instead.
        let mut ours = match &local {
            Some(_) => Some(dictionary_value_create()?),
            None => None,
        };
        if ours.as_ref().is_some_and(|ours| ours.set_bool(Some(&crate::web_scheme::OURS.into()), 1) == 0) {
            return None;
        }
        let browser = browser_host_create_browser_sync(
            Some(&window_info),
            Some(&mut client),
            Some(&url.into()),
            Some(&settings),
            ours.as_mut(),
            // A profile's own; none: the default one (the browser's folder).
            context.as_mut(),
        )?;
        let profile = profile.map(str::to_string);
        Some(Page {
            browser: Live::new(browser),
            frame,
            theme: (clear && !chat).then(crate::look::id),
            hidden: false,
            focused: false,
            profile,
            tools: None,
            asked: Vec::new(),
            inspects: None,
            relay: None,
            local: local.map(|(url, _)| url),
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_report_loads_images_fonts_styles_and_media_alone() {
            let parts =
                [ResourceType::IMAGE, ResourceType::FONT_RESOURCE, ResourceType::STYLESHEET, ResourceType::MEDIA];
            assert!(parts.iter().all(|kind| REPORT_PARTS.contains(kind)));
            let others = [
                ResourceType::MAIN_FRAME,
                ResourceType::SUB_FRAME,
                ResourceType::SCRIPT,
                ResourceType::SUB_RESOURCE,
                ResourceType::OBJECT,
                ResourceType::WORKER,
                ResourceType::SHARED_WORKER,
                ResourceType::PREFETCH,
                ResourceType::FAVICON,
                ResourceType::XHR,
                ResourceType::PING,
                ResourceType::SERVICE_WORKER,
                ResourceType::CSP_REPORT,
                ResourceType::PLUGIN_RESOURCE,
                ResourceType::NAVIGATION_PRELOAD_MAIN_FRAME,
                ResourceType::NAVIGATION_PRELOAD_SUB_FRAME,
            ];
            assert!(others.iter().all(|kind| !REPORT_PARTS.contains(kind)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine's page has its own address alone: nothing beside it, and no other page of ours.
    #[test]
    fn a_sealed_page_loads_itself_alone() {
        let path = std::path::Path::new("/h/evidence/1/1-0.sealed.html");
        let own = page_url(&OurPage::Sealed { path: path.to_string_lossy().into() }, path);
        assert_eq!(own, "ottospace://sealed/h/evidence/1/1-0.sealed.html");
        let file = |name: &str| file_sealed(&format!("file:///h/evidence/1/{name}"));
        assert!(file("1-0.sealed.html") && file("1-0.%73ealed.HTML?a#b") && file("%ff") && !file("1-0.html"));
        assert!(is_sealed(&own) && !is_sealed(&local_url(path)) && local_allows(&own, &own));
        for other in ["ottospace://sealed/h/evidence/1/a.png", "ottospace://local/h/evidence/1/a.png"] {
            assert!(!local_allows(&own, other) && beside_image(&own, other).is_none(), "{other}");
        }
    }

    /// A name the head does not give would draw as nothing; a colour by value no theme could change; and a rule
    /// out of the layer, or `!important`, would beat the app's own.
    #[test]
    fn an_apps_parts_use_the_heads_names_and_give_way_to_the_apps_own() {
        let head = app_head(&ottospace_core::theme::Theme::DARK, "", false);
        for used in PARTS.split("var(").skip(1).filter_map(|rest| rest.split([')', ',']).next()) {
            assert!(head.contains(&format!("{used}:")), "{used}");
        }
        assert!(PARTS.contains(".taloplex-row"));
        assert!(!PARTS.contains("!important") && !PARTS.contains("rgb") && !PARTS.contains(['<', '#']));
        assert!(head.contains("<style>@layer taloplex { :root{--taloplex-space-0-5:2px;"), "all of it in the layer");
    }

    #[test]
    fn a_desktops_page_loads_what_is_under_its_secret_alone() {
        let page = "http://127.0.0.1:5000/s3/vnc.html?path=s3/ws";
        for own in [page, "http://127.0.0.1:5000/s3/app/ui.js", "ws://127.0.0.1:5000/s3/s3/ws", "data:image/png,x"] {
            assert!(desk_allows(page, own), "{own}");
        }
        for other in [
            "http://127.0.0.1:5000/vnc.html",
            "http://127.0.0.1:5000/s4/",
            "http://127.0.0.1:5001/s3/",
            "http://127.0.0.1:5000@example.com/s3/",
            "https://example.com/",
            "file:///etc/hosts",
        ] {
            assert!(!desk_allows(page, other), "{other}");
        }
        assert!(!desk_allows("http://127.0.0.1:5000/", "http://127.0.0.1:5000/"), "no secret");
    }

    #[test]
    fn a_local_page_loads_its_own_file_and_data_alone() {
        let path = std::path::Path::new("/Users/me/My Notes/runs/3-1/réport.html");
        let own = local_url(path);
        assert_eq!(own, "ottospace://local/Users/me/My%20Notes/runs/3-1/r%C3%A9port.html");
        assert!(local_allows(&own, &own));
        let app = |id: &str| OurPage::App { id: id.into() };
        let file = std::path::Path::new("/a/index.html");
        let opened = opened_url(&app("wheel"), file, "0123456789abcdef");
        assert_eq!(opened, "ottospace://app-0123456789abcdef.a-wheel/index.html");
        assert!(is_app(&opened) && opened_as(&opened, &page_url(&app("wheel"), file)));
        assert!(!opened_as(&opened, &page_url(&app("heel"), file)));
        let again = opened_again(&opened, "fedcba9876543210").unwrap();
        assert!(again != opened && opened_as(&again, &page_url(&app("wheel"), file)));
        assert!(!opened_as(&own, &page_url(&app("wheel"), file)) && opened_as(&own, &own));
        assert!(local_allows(&own, &format!("{own}#section")));
        assert!(local_allows(&own, "data:image/png;base64,AAAA"));
        for refused in ["https://example.com/x.png", "file:///etc/passwd", &format!("{own}?x=1"), "javascript:1"] {
            assert!(!local_allows(&own, refused), "{refused}");
        }
    }

    #[test]
    fn a_local_page_loads_images_beside_it_alone() {
        let own = local_url(std::path::Path::new("/w/my brief/index.html"));
        let found = |url: &str| beside_image(&own, url);
        let shot = Some((std::path::PathBuf::from("/w/my brief/shot.png"), "image/png"));
        assert_eq!(found("ottospace://local/w/my%20brief/shot.png"), shot);
        assert_eq!(found("ottospace://image/w/my%20brief/shot.png#x"), shot);
        let deeper = found("ottospace://local/w/my%20brief/img/a.SVG");
        assert_eq!(deeper, Some(("/w/my brief/img/a.SVG".into(), "image/svg+xml")));
        let refused = [
            "ottospace://local/w/other/shot.png",
            "ottospace://local/w/my%20brief/../secret.png",
            "ottospace://local/w/my%20brief/%2E%2E/secret.png",
            "ottospace://local/w/my%20brief/..%2Fsecret.png",
            "ottospace://local/w/my%20brief//shot.png",
            "ottospace://local/w/my%20brief/notes.txt",
            "ottospace://local/w/my%20brief/index.html",
            "ottospace://local/w/my%20brief/shot.png?x=1",
            "ottospace://local/w/my%20brief/a%00.png",
            "ottospace://elsewhere/w/my%20brief/shot.png",
            "file:///w/my%20brief/shot.png",
            "ottospace://local/w/my%20briefcase/shot.png",
        ];
        for url in refused {
            assert_eq!(found(url), None, "{url}");
        }
    }

    #[test]
    fn a_range_is_one_span_cut_at_the_end() {
        assert_eq!(byte_range("bytes=0-", 100), Some((0, 99)));
        assert_eq!(byte_range("bytes=40-", 100), Some((40, 99)));
        assert_eq!(byte_range("bytes=10-19", 100), Some((10, 19)));
        assert_eq!(byte_range(" bytes = 10 - 500", 100), Some((10, 99)));
        for none in ["", "bytes=-50", "bytes=0-1,5-9", "bytes=100-", "bytes=20-10", "items=0-", "bytes=a-"] {
            assert_eq!(byte_range(none, 100), None, "{none}");
        }
        assert_eq!(byte_range("bytes=0-", 0), None);
    }

    #[test]
    fn a_local_page_loads_videos_beside_it_alone() {
        let own = local_url(std::path::Path::new("/w/my brief/index.html"));
        let found = |url: &str| beside_video(&own, url);
        let clip = Some((std::path::PathBuf::from("/w/my brief/clip.mp4"), "video/mp4"));
        assert_eq!(found("ottospace://local/w/my%20brief/clip.mp4"), clip);
        assert_eq!(found("ottospace://image/w/my%20brief/clip.mp4"), clip);
        assert_eq!(
            found("ottospace://local/w/my%20brief/v/a.WEBM"),
            Some(("/w/my brief/v/a.WEBM".into(), "video/webm"))
        );
        assert_eq!(found("ottospace://local/w/my%20brief/a.mov").map(|(_, mime)| mime), Some("video/quicktime"));
        // An image is no video, nor a video an image; and the image rules hold.
        assert_eq!(found("ottospace://local/w/my%20brief/shot.png"), None);
        assert_eq!(beside_image(&own, "ottospace://local/w/my%20brief/clip.mp4"), None);
        for url in [
            "ottospace://local/w/other/clip.mp4",
            "ottospace://local/w/my%20brief/../clip.mp4",
            "ottospace://local/w/my%20brief/clip.mp4?x",
        ] {
            assert_eq!(found(url), None, "{url}");
        }
    }

    #[test]
    fn an_image_through_a_symlinked_folder_out_of_the_pages_is_not_beside_it() {
        let root = crate::scratch::Scratch::dir(&format!("ottospace-beside-{}", std::process::id()));
        let root: &std::path::Path = root.as_ref();
        let (page, out) = (root.join("page"), root.join("out"));
        std::fs::create_dir_all(page.join("img")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        for file in [page.join("img/a.png"), out.join("b.png")] {
            std::fs::write(file, b"made up").unwrap();
        }
        std::os::unix::fs::symlink(&out, page.join("link")).unwrap();
        let own = local_url(&page.join("index.html"));
        let found = |name: &str| beside_image(&own, &local_url(&page.join(name))).map(|(path, _)| path);
        let real = found("img/a.png").is_some_and(|path| really_beside(&own, &path));
        let linked = found("link/b.png").is_some_and(|path| really_beside(&own, &path));
        assert_eq!((real, linked), (true, false));
    }

    #[test]
    fn a_report_loads_its_parts_over_https_from_public_hosts_alone() {
        let own = local_url(std::path::Path::new("/r/report.html"));
        let allowed = [
            own.as_str(),
            "data:image/png;base64,AAAA",
            "https://rust-lang.org/logos/rust-logo-128x128.png",
            "HTTPS://Example.COM./a.css",
            "https://cdn.example.com:443/font.woff2",
            "https://8.8.8.8/x.png",
            "https://172.32.0.1/x.png",
            "https://100.128.0.1/x.png",
            "https://[2606:4700::1111]/x.png",
            "https://[::ffff:8.8.8.8]/x.png",
        ];
        for url in allowed {
            assert!(report_loads(&own, url, true), "{url}");
        }
        // Not a part (a script, fetch, beacon, prefetch, frame): its own file and `data:` alone.
        for url in &allowed[2..] {
            assert!(!report_loads(&own, url, false), "{url}");
        }
        assert!(report_loads(&own, &own, false) && report_loads(&own, "data:text/css,a{}", false));
        let refused = [
            "http://example.com/x.png",
            "ws://example.com/",
            "wss://example.com/",
            "ftp://example.com/x",
            "file:///etc/passwd",
            "ottospace://local/r/other.html",
            "javascript:alert(1)",
            "blob:https://example.com/1",
            "https://localhost/x.png",
            "https://LOCALHOST./x.png",
            "https://app.localhost/x.png",
            "https://printer.local/x.png",
            "https://printer.local./x.png",
            "https://intranet/x.png",
            "https://router.home.arpa/x.png",
            "https://nas.lan/x.png",
            "https://host.internal/x.png",
            "https://box.localdomain/x.png",
            "https://example.com:8443/x.png",
            "https://example.com:80/x.png",
            "https://192.0.2.1/x.png",
            "https://[2002:7f00:1::]/x.png",
            "https://[2001::1]/x.png",
            "https://./x.png",
            "https://127.0.0.1:47886/x.png",
            "https://127.1/x.png",
            "https://2130706433/x.png",
            "https://0x7f.1/x.png",
            "https://0177.0.0.1/x.png",
            "https://127.0.0.1./x.png",
            "https://a@127.0.0.1/x.png",
            "https://example.com@127.0.0.1/x.png",
            "https:\\\\127.0.0.1\\x.png",
            "https://0.0.0.0/x.png",
            "https://0/x.png",
            "https://10.1.2.3/x.png",
            "https://172.16.0.1/x.png",
            "https://172.31.255.255/x.png",
            "https://192.168.1.1/x.png",
            "https://169.254.169.254/latest/meta-data/",
            "https://100.64.0.1/x.png",
            "https://100.127.255.255/x.png",
            "https://224.0.0.1/x.png",
            "https://255.255.255.255/x.png",
            "https://[::1]/x.png",
            "https://[::]/x.png",
            "https://[0:0:0:0:0:0:0:1]/x.png",
            "https://[::ffff:127.0.0.1]/x.png",
            "https://[::ffff:7f00:1]/x.png",
            "https://[::ffff:192.168.0.1]/x.png",
            "https://[fc00::1]/x.png",
            "https://[fd12:3456::1]/x.png",
            "https://[fe80::1]/x.png",
            "https://[ff02::1]/x.png",
            "not a url",
        ];
        for url in refused {
            assert!(!report_loads(&own, url, true), "{url}");
        }
    }
}
