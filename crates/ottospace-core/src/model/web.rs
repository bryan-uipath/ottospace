//! A web pane's address and history: the user types where it goes (its address, a field in its
//! header) and steps back, forward or reloads; the page says where it went.

use serde::{Deserialize, Serialize};

use super::{Action, Effect, Kind, Model, Origin, PaneId};
use crate::edit::{Edit, Field};
use crate::inline_input::InlineInput;
use crate::tasks::TaskId;

/// Why a client's address, step or field key is refused: a page goes where the user says.
pub(crate) const USERS_ALONE: &str = "only the user takes a web page somewhere";
/// Why a client's word of where a page went is refused.
pub(crate) const SHELLS_ALONE: &str = "only the page says where it went";

/// The longest address typed: a browser's own limit is near this.
const MAX_ADDRESS: usize = 8192;

/// A page of ottospace's own in a pane (`Kind::Page`): where its file is, the shell resolves and
/// checks; it loads nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum Page {
    /// A routine run's `report.html` (`routines::report_path`).
    Report { task: crate::tasks::TaskId },
    /// What a task's agent did in the desktop's windows (`audit`), step by step: its audit's `steps.jsonl`.
    Steps { task: crate::tasks::TaskId },
    /// An HTML file an agent opened (`OpenPage`): its absolute path.
    File { path: String },
    /// A page a machine's agent attached (`sealed`), by its kept copy's path: no network, no other file, no way out.
    Sealed { path: String },
    /// An app of the user's (`applets`), by its id: its folder's `index.html`.
    App { id: String },
    /// A machine's desktop (`hosts`), as its provider's `desktop` serves it: that one page alone. Its id is
    /// never in the state.
    Desktop {
        #[serde(skip_serializing)]
        host: crate::hosts::HostId,
    },
}

/// How large a page's picture (`picture`, pixels, painted at `scale`) is drawn in its place (points): it
/// fills the place once painted at its size (to a point: Chromium's sizes are whole points). Until
/// then, its place resized, at its own size from the top left, cut or with ground beside it: never
/// stretched. e.g. 500 wide in a place now 1000: 500.
pub fn picture_size(place: (f32, f32), picture: (usize, usize), scale: f32) -> (f32, f32) {
    let own = (picture.0 as f32 / scale, picture.1 as f32 / scale);
    let near = |own: f32, place: f32| (own - place).abs() <= 1.;
    if near(own.0, place.0) && near(own.1, place.1) { place } else { own }
}

/// A step through a page's history, or a reload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebStep {
    Back,
    Forward,
    Reload,
}

/// The web helper's exit when it cannot confirm WebRTC taken out of a page of ours
/// (`bin/web_helper.rs`): no Chromium result code (those end at 43, sandbox ones start at 7006).
pub const WEBRTC_EXIT: i32 = 77;

/// How a page's renderer ended, as Chromium says (`on_render_process_terminated`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", content = "code", rename_all = "snake_case")]
pub enum RendererEnd {
    /// Exited with this non-zero status.
    Exited(i32),
    /// Killed (SIGKILL, or by the system): Chromium's code.
    Killed(i32),
    /// Crashed: its signal.
    Crashed(i32),
    OutOfMemory,
    /// Never started.
    NotLaunched,
    /// It runs, or never opened, and has drawn nothing for too long.
    Silent,
    /// Any other end Chromium names: its code.
    Other(i32),
}

impl RendererEnd {
    /// A non-zero exit as Chromium gives it: on macOS the raw wait status (`_exit(77)`: 19712),
    /// else the status itself. Either way the status (77).
    pub fn exited(code: i32) -> Self {
        let raw = code > 0xff && code & 0x7f == 0;
        Self::Exited(if raw { (code >> 8) & 0xff } else { code })
    }

    /// The signal that ended it, as Chromium gives it on macOS (the raw wait status): SIGSEGV
    /// with its core dumped is 139, signal 11.
    pub fn signal(code: i32) -> i32 {
        code & 0x7f
    }
}

/// Why a page (a web page, a report, the conversation) is not shown: its renderer ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageStop {
    pub end: RendererEnd,
}

impl PageStop {
    /// The helper quit rather than run the page with WebRTC in it.
    pub fn webrtc(self) -> bool {
        self.end == RendererEnd::Exited(WEBRTC_EXIT)
    }

    /// `webrtc` or `crashed`: for the state and the event log.
    pub fn kind(self) -> &'static str {
        match self.end {
            _ if self.webrtc() => "webrtc",
            RendererEnd::Silent => "silent",
            _ => "crashed",
        }
    }

    /// Reload is offered after a crash, never after the WebRTC stop: it would stop again, every time.
    pub fn reloads(self) -> bool {
        !self.webrtc()
    }

    /// The page's headline.
    pub fn title(self) -> &'static str {
        match self.end {
            _ if self.webrtc() => "Stopped for safety",
            RendererEnd::Silent => "This page is not answering",
            _ => "This page crashed",
        }
    }

    /// What it means, in a sentence.
    pub fn summary(self) -> &'static str {
        if self.webrtc() {
            "WebRTC couldn't be removed from this page, so it wasn't run."
        } else if self.end == RendererEnd::Silent {
            "It has not drawn the conversation, which goes on. Reload opens it again."
        } else {
            "Its renderer ended while the page was open. Reload opens it again."
        }
    }

    /// The error itself: what ended the renderer, and its status.
    pub fn detail(self) -> String {
        match self.end {
            RendererEnd::Exited(WEBRTC_EXIT) => {
                format!("Renderer exited with status {WEBRTC_EXIT}: WebRTC's removal was not confirmed")
            }
            RendererEnd::Exited(code) => format!("Renderer exited with status {code}"),
            // Chromium's `RESULT_CODE_KILLED_BAD_MESSAGE`: it broke a rule of what a page may ask.
            RendererEnd::Killed(3) => "Chromium killed the renderer for a bad message (code 3)".into(),
            RendererEnd::Killed(code) => format!("Renderer was killed (code {code})"),
            RendererEnd::Crashed(signal) => format!("Renderer crashed (signal {signal})"),
            RendererEnd::OutOfMemory => "Renderer ran out of memory".into(),
            RendererEnd::NotLaunched => "Renderer never started".into(),
            RendererEnd::Silent => "No frame from its renderer in 10 s".into(),
            RendererEnd::Other(code) => format!("Renderer ended (code {code})"),
        }
    }
}

/// A web page's address as it is kept and shown: `http` or `https`, no space or control
/// character, at most `MAX_ADDRESS` bytes; escapes (`%20`) kept as they are. Its host may be any:
/// Chromium judges it.
pub(crate) fn web_url(url: &str) -> Option<String> {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    let web = lower.starts_with("http://") || lower.starts_with("https://");
    let clean = !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\');
    // A host, and no user or password before it (`https://example.com@evil.example`): the header
    // would name a site the page is not on.
    let host = url.split_once("://").map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or_default());
    let plain = host.is_some_and(|host| !host.is_empty() && !host.contains('@'));
    (web && clean && plain && url.len() <= MAX_ADDRESS).then(|| url.to_string())
}

/// A local file's address as kept and shown: `file:///` and an absolute path, no host, no space or
/// control character (escaped: `%20`), at most `MAX_ADDRESS` bytes.
fn file_url(url: &str) -> Option<String> {
    let path = url.get(..8).filter(|scheme| scheme.eq_ignore_ascii_case("file:///")).map(|_| &url[7..])?;
    let clean = !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\');
    (clean && path.len() > 1 && url.len() <= MAX_ADDRESS).then(|| url.to_string())
}

/// A file page's name for its title, as a viewer's: `file:///tmp/a%20b.html?x#y` → `a b.html`.
/// None: not a file's address.
pub fn file_name(url: &str) -> Option<String> {
    let path = file_url(url)?[7..].split(['?', '#']).next().unwrap_or_default().trim_end_matches('/').to_string();
    let last = path.rsplit('/').next().unwrap_or_default();
    Some(crate::links::decode(last).unwrap_or_else(|| last.to_string()))
}

/// A file address's path, decoded, no query or fragment: `file:///tmp/caf%C3%A9.html#x` → `/tmp/café.html`.
pub(crate) fn file_path(url: &str) -> Option<String> {
    let path = file_url(url)?[7..].split(['?', '#']).next().unwrap_or_default().to_string();
    Some(crate::links::decode(&path).unwrap_or(path))
}

/// What a web pane may show: a web page (`web_url`) or a local file (`file_url`).
pub(crate) fn page_url(url: &str) -> Option<String> {
    web_url(url).or_else(|| file_url(url))
}

/// Why a task may not read or act on a web pane: it shows no web page (a local file, or none known).
pub(crate) const FILES_USERS: &str = "shows no web page (a local file, or none yet): no task reads or acts on it";

/// How the kept copy of a page a machine's agent attached ends: said by its name, it stays sealed though its
/// task or its record is gone.
const SEALED: &str = ".sealed.html";

/// `name`, a kept copy's, as a machine's page: `1-0.html` → `1-0.sealed.html`.
pub fn seal(name: &str) -> String {
    format!("{}{SEALED}", name.rsplit_once('.').map_or(name, |(stem, _)| stem))
}

/// Whether the file at `path` opens as `Page::Sealed` alone, whatever opens it. In any case the disk takes for the
/// same: `ſ` (U+017F) is an `s` to it.
pub fn sealed(path: &str) -> bool {
    path.to_uppercase().ends_with(&SEALED.to_uppercase())
}

/// The pane that shows the HTML file at `path` as a page: a machine's sealed, any other a web pane on its
/// `file:///` address. None: no address takes it.
pub(super) fn file_kind(path: &str) -> Option<Kind> {
    let url = address(path)?;
    Some(match sealed(path) {
        true => Kind::Page { page: Page::Sealed { path: path.into() } },
        false => Kind::Web { url, profile: None },
    })
}

/// Whether a pane of `kind` shows the file at `path` as a page.
pub(super) fn on_file(kind: &Kind, path: &str) -> bool {
    match kind {
        Kind::Web { url, .. } => file_path(url).as_deref() == Some(path),
        Kind::Page { page: Page::Sealed { path: of } } => of == path,
        _ => false,
    }
}

/// Why a machine's page does not open at a typed address.
const SEALED_ELSEWHERE: &str = "A machine's page opens from its task's evidence";

/// Why a typed address opens nothing, for the toast.
pub(crate) const NOT_AN_ADDRESS: &str = "Not an address: try https://… or a file's /path";

/// A profile's name as kept (`Kind::Web::profile`), from what was typed: lower case, letters,
/// digits, `-` and `_`, at most 32. None: none of them, or `default` (the default profile is none).
pub fn profile_name(typed: &str) -> Option<String> {
    let name = typed.trim().to_lowercase();
    let fits =
        !name.is_empty() && name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    (fits && name != "default").then_some(name)
}

/// `url` with no user or password before its host: `https://u:p@example.com/x` →
/// `https://example.com/x`. Only a page's own address is cleaned so: a typed one with them is refused.
fn without_user(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_string() };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..end].rfind('@') {
        Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
        None => url.to_string(),
    }
}

/// What a typed address opens: as typed with `http` or `https`; a host with a port, or a local
/// one, with `http://` (`localhost:3000`, `127.0.0.1:8080/x`, `[::1]:3000`); any other host with
/// `https://` (`example.com/a`); a local file as `file:///path`, or an absolute path, its spaces
/// escaped (`/tmp/a b#1.html` → `file:///tmp/a%20b%231.html`). None: another scheme (`javascript:`), a
/// space in an address, or nothing.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let lower = typed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return web_url(typed);
    }
    if lower.starts_with("file:") {
        return file_url(typed);
    }
    if typed.starts_with('/') {
        let escaped = typed.replace('%', "%25").replace(' ', "%20").replace('#', "%23").replace('?', "%3F");
        return file_url(&format!("file://{escaped}"));
    }
    let host_port = typed.split(['/', '?', '#']).next().unwrap_or_default();
    if host_port.contains('@') {
        return None;
    }
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => (host, true),
        // A colon with no port after it: a scheme of its own (`javascript:x`, `mailto:a@b`).
        Some(_) => return None,
        None => (host_port, false),
    };
    let local = host == "localhost" || host.starts_with("127.") || host == "[::1]";
    let scheme = if port || local { "http" } else { "https" };
    web_url(&format!("{scheme}://{typed}"))
}

/// A typed `~/path` as the path in the user's folder `home`: `~/r/a.html` → `/Users/me/r/a.html`.
/// None: a `~` path with no absolute home known (never sent to the web as `https://~/…`).
fn in_home(typed: &str, home: Option<&str>) -> Option<String> {
    let typed = typed.trim();
    let tilde = typed.strip_prefix('~').is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    match home.filter(|home| home.starts_with('/')) {
        Some(home) => Some(crate::settings::expand_home(typed, home)),
        None => (!tilde).then(|| typed.to_string()),
    }
}

impl Model {
    /// The user's ⌘B or ⌘⇧B (`axis` its way): a web pane beside the focused one, its address to
    /// type. ⌘B on a web pane: that pane's address.
    pub(crate) fn web_new(&mut self, axis: crate::layout::Axis, effects: &mut Vec<Effect>) {
        let web = |m: &Model| m.focused.filter(|id| matches!(m.pane(*id).map(|p| &p.kind), Some(Kind::Web { .. })));
        if axis == crate::layout::Axis::Right
            && !self.talk_typing_free()
            && let Some(id) = web(self)
        {
            return self.web_address_edit(id, effects);
        }
        self.web_beside(axis, effects);
    }

    /// A conversation has the keys, no key reference over it: ⌘B there opens a new page, which takes them.
    fn talk_typing_free(&self) -> bool {
        self.mode() == super::Mode::Talk && !self.keys
    }

    /// A new web pane `axis` of the focused one (the picker's Web page, always), its address to type.
    pub(crate) fn web_beside(&mut self, axis: crate::layout::Axis, effects: &mut Vec<Effect>) {
        let web = |m: &Model| m.focused.filter(|id| matches!(m.pane(*id).map(|p| &p.kind), Some(Kind::Web { .. })));
        if !self.inline_may_start() && !self.talk_typing_free() {
            return;
        }
        // The focused web pane's profile: a page beside a work page logs in as work.
        let profile = self.web_profile_here();
        self.open(Kind::Web { url: String::new(), profile }, axis, None, effects);
        if let Some(id) = web(self) {
            self.web_address_edit(id, effects);
        }
    }

    /// The user's ⌥⌘I or ⌥⌘⇧I: the focused page's DevTools in a pane `axis` of it, or the one open
    /// already focused. On a DevTools pane: its page, focused. A page with no address has none.
    pub(crate) fn web_tools(&mut self, axis: crate::layout::Axis, effects: &mut Vec<Effect>) {
        if let Some(focused) = self.focused {
            self.web_tools_of(focused, axis, effects);
        }
    }

    /// `web_tools` of `pane`, focused or not (its ⋯'s Open DevTools).
    pub(crate) fn web_tools_of(&mut self, pane: PaneId, axis: crate::layout::Axis, effects: &mut Vec<Effect>) {
        match self.pane(pane).map(|p| p.kind.clone()) {
            Some(Kind::WebTools { of }) => {
                (self.list, self.rail_focus) = (None, None);
                self.focus(of, effects);
            }
            Some(Kind::Web { url, .. }) if !url.is_empty() => {
                // A pane takes the keyboard: the list and the rail give it up (`link_open`).
                (self.list, self.rail_focus) = (None, None);
                let tools = Kind::WebTools { of: pane };
                match self.panes.iter().find(|p| p.kind == tools).map(|p| p.id) {
                    Some(open) => self.focus(open, effects),
                    None => {
                        self.open(tools, axis, Some(pane), effects);
                    }
                }
            }
            _ => {}
        }
    }

    /// The user's click on web pane `pane`'s address, ⌘L or ⌘B: the pane focused (its page has the keys
    /// after ↵), its URL in a field there, all selected.
    pub(crate) fn web_address_edit(&mut self, pane: PaneId, effects: &mut Vec<Effect>) {
        let Some(Kind::Web { url, .. }) = self.pane(pane).map(|p| &p.kind) else { return };
        // Only a pane on show has its address to click: none of another tab.
        if !self.inline_may_start() || !self.on_show(pane) {
            return;
        }
        let url = url.clone();
        self.focus(pane, effects);
        let mut text = Field::new(&url, MAX_ADDRESS);
        text.apply(Edit::SelectAll);
        self.inline_input = Some(InlineInput::Address { pane, text });
    }

    /// What the user's ⌘L does on a web page: its address to type, or, typed in already, all of it
    /// selected again, words kept. None: no page has the keyboard, or a client's key: ⌘L is the
    /// conversation's (`TalkKeys`).
    pub fn address_key(&self, by: Origin) -> Option<Action> {
        // A dialog over the page has the keyboard, though `keyboard_web` still names the page.
        if by != Origin::User || self.slot_dialog.is_some() || self.cookie_import.is_some() {
            return None;
        }
        if matches!(self.field(), Some(("address", _))) {
            return Some(Action::FieldEdit { edit: Edit::SelectAll });
        }
        let pane = self.keyboard_web()?;
        matches!(self.pane(pane)?.kind, Kind::Web { .. }).then_some(Action::WebAddressEdit { pane })
    }

    /// ↵ in the address: an address goes (`Effect::WebLoad`) and is the pane's; anything else
    /// leaves the field open, as typed, and the toast says why.
    pub(crate) fn web_address_submit(&mut self, pane: PaneId, typed: &str, effects: &mut Vec<Effect>) {
        let Some(url) = in_home(typed, self.home.as_deref()).and_then(|typed| address(&typed)) else {
            return effects.push(Effect::Notice { text: NOT_AN_ADDRESS.into() });
        };
        if file_path(&url).is_some_and(|path| sealed(&path)) {
            return effects.push(Effect::Notice { text: SEALED_ELSEWHERE.into() });
        }
        self.inline_input = None;
        if let Some(found) = self.panes.iter_mut().find(|p| p.id == pane)
            && let Kind::Web { url: was, .. } = &mut found.kind
        {
            *was = url.clone();
            effects.push(Effect::WebLoad { pane, url });
        }
    }

    /// The page of web pane `pane` went to `url` (a link, its history): kept as its own, its
    /// user and password taken out (the header names the host the page is on). Not a web address
    /// or a file (`about:blank`, an error page's): none, never the address before, which the page has left.
    pub(crate) fn web_at(&mut self, pane: PaneId, url: &str) {
        let url = page_url(&without_user(url)).unwrap_or_default();
        if let Some(found) = self.panes.iter_mut().find(|p| p.id == pane)
            && let Kind::Web { url: was, .. } = &mut found.kind
        {
            if !was.is_empty() && !url.is_empty() {
                self.agent.landed.entry(pane).or_insert_with(|| (was.clone(), url.clone()));
            }
            *was = url;
        }
    }

    /// Whether web pane `pane` shows anything but a web page (`web_url`): a local file, or an
    /// address not kept (none). Never a task's: fails closed. False for any other pane.
    pub fn shows_no_web_page(&self, pane: PaneId) -> bool {
        matches!(self.pane(pane).map(|p| &p.kind), Some(Kind::Web { url, .. }) if web_url(url).is_none())
    }

    /// The focused web pane's profile: a new page's (⌘B, a link opened beside it).
    pub(crate) fn web_profile_here(&self) -> Option<String> {
        match self.focused.and_then(|id| self.pane(id)).map(|p| &p.kind) {
            Some(Kind::Web { profile, .. }) => profile.clone(),
            _ => None,
        }
    }

    /// Whether task `task`'s agent may open a page in profile `profile` (none: `default`): the flag on,
    /// a profile there (`default`, listed, or an open pane's) and not at `off`, and fewer than
    /// `OPENED_MOST` of its own open. The profile as a pane keeps it (none: the default).
    pub fn web_open_check(&self, task: TaskId, profile: Option<&str>) -> Result<Option<String>, String> {
        use crate::agent_mode::{DEFAULT_PROFILE, Level, NO_SUCH_PROFILE, OPENED_MOST};
        if !self.features.on(crate::features::Feature::WebDevtools) {
            return Err(crate::features::Feature::WebDevtools.off().into());
        }
        let name = match profile.map(str::trim) {
            None => DEFAULT_PROFILE.to_string(),
            Some(typed) if typed.eq_ignore_ascii_case(DEFAULT_PROFILE) => DEFAULT_PROFILE.to_string(),
            Some(typed) => profile_name(typed).ok_or(NO_SUCH_PROFILE)?,
        };
        let there = name == DEFAULT_PROFILE
            || self.agent.profiles.contains_key(&name)
            || self.panes.iter().any(|pane| self.profile_of(pane.id).as_deref() == Some(name.as_str()));
        if !there || self.profile_rule(&name).0 == Level::Off {
            return Err(NO_SUCH_PROFILE.into());
        }
        if self.agent.opened.values().filter(|by| **by == task).count() >= OPENED_MOST {
            return Err(format!("your task has {OPENED_MOST} pages open by web_open: close one first"));
        }
        Ok((name != DEFAULT_PROFILE).then_some(name))
    }

    /// `WebOpen`: the page in a pane of the task's workspace: a tab over its last (`opened_drawn`), else on
    /// show, a split beside its conversation, the keyboard where it was; else in its tab behind. Checked
    /// again: a rule changed since the shell asked stops it.
    pub(crate) fn web_open(&mut self, task: TaskId, url: String, profile: Option<String>, effects: &mut Vec<Effect>) {
        // The user opens pages with their own keys and clicks: this is an agent's.
        if self.by_user {
            return;
        }
        let Ok(profile) = self.web_open_check(task, profile.as_deref()) else { return };
        if web_url(&url).is_none() {
            return;
        }
        let kind = Kind::Web { url, profile };
        let id = match self.opened_drawn(task) {
            // `owner_place`: a workspace closing takes none, and one off screen is marked.
            Some(at) if self.owner_place(task, Some(at)).is_some() => Some(self.open_tab(at, kind, effects)),
            Some(_) => None,
            None => self.open_beside_talk(task, kind, crate::layout::Axis::Right, effects),
        };
        if let Some(id) = id {
            self.agent.opened.insert(id, task);
        }
    }

    /// The page task `task`'s agent opened that is drawn in its workspace: its next one is a tab there, not one
    /// more split. Never one with the focus, there or kept for the user's return: they may be typing in it. Nor the
    /// one on the rail's display: a tab over it would send it home.
    fn opened_drawn(&self, task: TaskId) -> Option<PaneId> {
        let theirs = |id: &PaneId| {
            self.agent.opened.get(id) == Some(&task)
                && self.stage() != Some(*id)
                && self.focused != Some(*id)
                && self.tabs.iter().all(|tab| tab.focused != Some(*id))
        };
        let tabs = self.space_tabs(&self.task_space(task));
        tabs.into_iter().flat_map(|at| self.leaves_of(at)).find(theirs)
    }

    /// A pane of `kind` a task's agent asked for, in its workspace (`owner_place`), never taking the
    /// keyboard; `None`: its workspace is gone.
    pub(super) fn open_beside_talk(
        &mut self,
        task: TaskId,
        kind: Kind,
        axis: crate::layout::Axis,
        effects: &mut Vec<Effect>,
    ) -> Option<PaneId> {
        Some(match self.owner_place(task, None) {
            None => return None,
            Some(super::spaces::Place::Behind(at, from)) => {
                self.open_in_background(at, kind, axis, from, false, effects)
            }
            // On show: a split beside its conversation, as `open_file`'s; the keyboard stays where it was.
            // Not `open`: it would take the keyboard, end a mode or fill an empty pane.
            // A first pane no one's keys are in would take them: in a tab behind instead.
            Some(super::spaces::Place::Shown(None)) if self.focused.is_none() && self.keys_to_pane() => {
                let at = self.push_tab_behind(self.task_space(task));
                self.open_in_background(at, kind, axis, None, false, effects)
            }
            Some(super::spaces::Place::Shown(from)) => {
                let was = self.focused;
                // Beside its conversation, else the focused pane (as `open_page`): never the whole tab.
                let id = self.add(kind, from.or(was), axis);
                // A tab's first pane must be focused; the conversation keeps the keyboard (`talk.keys`).
                self.focused = was.or(Some(id));
                effects.push(Effect::Opened(id));
                id
            }
        })
    }

    /// The user's choice of web pane `pane`'s profile (none: the default); a name only as
    /// `profile_name` keeps it. Its page opens again in that profile (the shell's).
    pub(crate) fn web_profile(&mut self, pane: PaneId, chosen: Option<String>) {
        let chosen = match chosen {
            Some(typed) => match profile_name(&typed) {
                Some(name) => Some(name),
                None if typed.trim().eq_ignore_ascii_case("default") => None,
                None => return,
            },
            None => None,
        };
        if let Some(found) = self.panes.iter_mut().find(|p| p.id == pane)
            && let Kind::Web { profile, .. } = &mut found.kind
            && *profile != chosen
        {
            *profile = chosen;
            // Other logins: the grant was for the page in the profile before. Off, as the user's pick.
            if let Some(grant) = self.agent.panes.get_mut(&pane) {
                grant.level = crate::agent_mode::Level::Off;
            }
            self.agent.chosen.insert(pane, crate::agent_mode::Level::Off);
            // The page closes with its asks; the new profile's answers are read once it opens.
            self.local_asks.retain(|a| a.pane != pane);
            self.local_kept.remove(&pane);
        }
    }

    /// The pane showing `page`: one on show first. Not a closing workspace's.
    pub fn page_pane(&self, page: &Page) -> Option<PaneId> {
        self.pane_where(|p| matches!(&p.kind, Kind::Page { page: of } if of == page))
    }

    /// The panes showing a machine's desktop.
    pub fn desktop_panes(&self) -> impl Iterator<Item = (PaneId, &crate::hosts::HostId)> {
        self.panes.iter().filter_map(|pane| match &pane.kind {
            Kind::Page { page: Page::Desktop { host } } => Some((pane.id, host)),
            _ => None,
        })
    }

    /// `page` beside the focused pane, or the pane showing it focused. A report only while its run
    /// has an HTML one; an app only while it is listed and opens; a desktop only over a link that is up.
    pub(crate) fn page_open(&mut self, page: Page, effects: &mut Vec<Effect>) {
        let there = match &page {
            Page::Report { task } => {
                self.tasks.get(*task).and_then(|t| t.report) == Some(crate::routines::Report::Html)
            }
            Page::Steps { task } => self.audited(*task),
            Page::File { .. } | Page::Sealed { .. } => false,
            Page::App { id } => self.applets.listed.iter().any(|app| app.id == *id && app.why.is_none()),
            Page::Desktop { host } => self.host_desktop(host),
        };
        if !there {
            return;
        }
        // A pane takes the keyboard: the list and the rail give it up.
        (self.list, self.rail_focus) = (None, None);
        match self.page_pane(&page) {
            Some(id) => self.focus(id, effects),
            None => drop(self.open(Kind::Page { page }, crate::layout::Axis::Right, None, effects)),
        }
    }

    /// `OpenPage`: a pane showing the file as a page (`file_kind`) right of `beside`
    /// (default: the focused pane), taking no keyboard: an agent shows the person a page, it never
    /// takes their typing. One showing it already reloads (the agent rewrote it). A `beside` not on
    /// show: nothing, no tab switched. Task `owner`'s: in its workspace (`owner_place`); off screen,
    /// in its tab behind.
    pub(crate) fn page_file_open(
        &mut self,
        path: String,
        beside: Option<PaneId>,
        owner: Option<crate::tasks::TaskId>,
        tab: bool,
        effects: &mut Vec<Effect>,
    ) {
        if !crate::viewer::sound(&path) {
            return;
        }
        let Some(kind) = file_kind(&path) else { return };
        // A sealed one's copy never changes: nothing to load again.
        let again = !sealed(&path);
        let reload = |pane| again.then_some(Effect::WebGo { pane, step: WebStep::Reload, user: false });
        let named = beside;
        // An owner's: where its workspace takes it, and a pane there showing it already reloads.
        let beside = match owner.map(|owner| self.owner_place(owner, beside)) {
            Some(None) => return,
            Some(Some(super::spaces::Place::Behind(at, from))) => {
                let showing = self.with_stacked(self.leaves_of(at)).into_iter().find(|id| self.shows_file(*id, &path));
                if let Some(id) = showing {
                    return effects.extend(reload(id));
                }
                match tab.then(|| self.tab_target(at, named.and(from))).flatten() {
                    Some(to) => self.open_tab(to, kind, effects),
                    None => self.open_in_background(at, kind, crate::layout::Axis::Right, from, true, effects),
                };
                return;
            }
            Some(Some(super::spaces::Place::Shown(from))) => {
                let held = self.with_stacked(self.leaves_of(self.active));
                if let Some(id) = held.into_iter().find(|id| self.shows_file(*id, &path)) {
                    return effects.extend(reload(id));
                }
                from
            }
            // A pane kept behind a pane tab stands for its stack's place.
            None if beside.is_some_and(|id| !self.shown_panes().contains(&self.shown_of(id))) => return,
            None => match self.pane_where(|p| on_file(&p.kind, &path)) {
                Some(id) => return effects.extend(reload(id)),
                None => beside,
            },
        };
        // A tab joins the pane named, else a file's or page's: never an owner's conversation unnamed.
        let named = if owner.is_some() { named.and(beside) } else { beside };
        if let Some(to) = tab.then(|| self.tab_target(self.active, named)).flatten() {
            self.open_tab(to, kind, effects);
            return;
        }
        let keyboard = self.focused;
        let id = self.add(kind, beside.or(keyboard), crate::layout::Axis::Right);
        self.focused = keyboard.or(Some(id));
        effects.push(Effect::Opened(id));
    }

    /// Pane `id` shows the file at `path` as a page (Chromium's escaping aside), not in a closing workspace.
    fn shows_file(&self, id: PaneId, path: &str) -> bool {
        self.pane(id).is_some_and(|p| on_file(&p.kind, path)) && !self.in_closing(id) && self.asker_reaches(id)
    }

    /// The web pane whose address passes `on`: one on show first. Not a closing workspace's.
    pub(crate) fn web_pane(&self, on: impl Fn(&str) -> bool) -> Option<PaneId> {
        self.pane_where(|p| matches!(&p.kind, Kind::Web { url, .. } if on(url)))
    }

    /// The pane that passes `on`: one on show first. Not a closing workspace's.
    pub(crate) fn pane_where(&self, on: impl Fn(&super::Pane) -> bool) -> Option<PaneId> {
        let open: Vec<PaneId> = self.panes.iter().filter(|p| on(p) && !self.in_closing(p.id)).map(|p| p.id).collect();
        open.iter().find(|id| self.on_show(**id)).or(open.first()).copied()
    }

    /// What a page's header says in place of an address: `report · made-up-ci`, `brief.html`.
    pub fn page_title(&self, page: &Page) -> String {
        let task = match page {
            Page::Report { task } => task,
            Page::Steps { task } => {
                let title = self.tasks.get(*task).map_or("", |t| &t.title);
                return format!("What it did · {title}");
            }
            Page::File { path } => return path.rsplit('/').next().unwrap_or_default().to_string(),
            // As its agent named it.
            Page::Sealed { path } => {
                let file = path.rsplit('/').next().unwrap_or_default();
                let piece = self.evidence.list.iter().find(|p| p.file == file);
                return piece.map_or(file, |p| &p.name).to_string();
            }
            Page::App { id } => return self.applets.name(id).to_string(),
            Page::Desktop { host } => return format!("{} · desktop", self.host_name(host)),
        };
        let run = self.tasks.get(*task);
        let name = run.map(|t| t.routine.as_deref().map_or_else(|| t.title.clone(), crate::routines::shown));
        let name = name.unwrap_or_default();
        format!("report · {name}")
    }

    /// The user's Reload on a page of ours that `stop`ped, in pane `pane` (None: the drawer's
    /// conversation): opened again, unless it was the WebRTC stop.
    pub(crate) fn page_reload(&mut self, pane: Option<PaneId>, stop: PageStop, effects: &mut Vec<Effect>) {
        let ours = |id| matches!(self.pane(id).map(|p| &p.kind), Some(Kind::Page { .. } | Kind::Conversation { .. }));
        if stop.reloads() && pane.is_none_or(ours) {
            // It opens as the app is kept: its draft waits.
            if pane.is_some() && self.design.as_ref().map(|d| d.pane) == pane {
                self.design_close(effects);
            }
            effects.push(Effect::PageReload { pane });
        }
    }

    /// An address typed for a pane that closed meanwhile: the typing ends.
    pub(crate) fn settle_web_address(&mut self) {
        if let Some(InlineInput::Address { pane, .. }) = &self.inline_input
            && !self.panes.iter().any(|p| p.id == *pane)
        {
            self.inline_input = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Axis;

    #[test]
    fn a_pages_picture_fills_a_place_of_its_size_and_is_never_stretched_in_another() {
        let size = |place, picture| picture_size(place, picture, 2.);
        assert_eq!(size((500.5, 300.), (1000, 600)), (500.5, 300.), "to a point: the place whole");
        assert_eq!(size((1000., 300.), (1000, 600)), (500., 300.), "a pane beside it closed");
        assert_eq!(size((250., 300.), (1000, 600)), (500., 300.), "narrower: cut");
        assert_eq!(size((500., 150.), (1000, 600)), (500., 300.), "shorter: cut");
        assert_eq!(picture_size((500., 300.), (500, 300), 1.), (500., 300.));
    }

    fn web(m: &mut Model) -> PaneId {
        m.update(Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false });
        m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).unwrap_or_default()
    }

    fn url(m: &Model, pane: PaneId) -> Option<String> {
        match &m.pane(pane)?.kind {
            Kind::Web { url, .. } => Some(url.clone()),
            _ => None,
        }
    }

    #[test]
    fn an_address_is_a_web_page_and_nothing_else() {
        assert_eq!(address("example.com/a"), Some("https://example.com/a".into()));
        assert_eq!(address("  http://example.com  "), Some("http://example.com".into()));
        assert_eq!(address("HTTPS://Example.com"), Some("HTTPS://Example.com".into()));
        assert_eq!(address("localhost:3000/x"), Some("http://localhost:3000/x".into()));
        assert_eq!(address("127.0.0.1:8799/a"), Some("http://127.0.0.1:8799/a".into()));
        assert_eq!(address("myhost:8080"), Some("http://myhost:8080".into()));
        assert_eq!(address("[::1]:3000"), Some("http://[::1]:3000".into()));
        assert_eq!(address("localhost"), Some("http://localhost".into()));
        // Escapes are kept, a long address too.
        assert_eq!(address("https://example.com/Q4%20report"), Some("https://example.com/Q4%20report".into()));
        let long = format!("https://example.com/?q={}", "a".repeat(4000));
        assert_eq!(address(&long), Some(long.clone()));
        // A local file: its URL, or a path.
        assert_eq!(address("file:///tmp/m/index.html"), Some("file:///tmp/m/index.html".into()));
        assert_eq!(address(" /tmp/m/index.html "), Some("file:///tmp/m/index.html".into()));
        assert_eq!(address("/tmp/a b%.html"), Some("file:///tmp/a%20b%25.html".into()));
        assert_eq!(address("/tmp/q4#1?.html"), Some("file:///tmp/q4%231%3F.html".into()));
        // Its title: the file's name, decoded, never a query or fragment.
        assert_eq!(file_name("file:///tmp/a%20b.html?token=x#s/2"), Some("a b.html".into()));
        assert_eq!(file_name("file:///tmp/docs/"), Some("docs".into()));
        assert_eq!(file_name("https://example.com/a.html"), None);
        let refused = [
            "",
            "two words",
            "javascript:alert(1)",
            "file://host/etc/passwd",
            "file:///",
            "file:///a b",
            "/",
            "data:text/html,x",
            "about:blank",
            "mailto:a@b.c",
            "https://",
            // A user before the host: the header would name another site.
            "https://example.com@evil.example/",
            "example.com@evil.example",
            "https://user:pw@example.com",
            "https:\\\\evil.example",
        ];
        for refused in refused {
            assert_eq!(address(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_typed_file_opens_and_stays_the_pages() {
        let mut m = Model::default();
        let pane = web(&mut m);
        m.update(Action::WebAddressEdit { pane });
        m.update(Action::FieldEdit { edit: Edit::Insert("/tmp/m/index.html".into()) });
        let effects = m.update(Action::InlineSubmit);
        let file = "file:///tmp/m/index.html".to_string();
        assert!(effects.contains(&Effect::WebLoad { pane, url: file.clone() }), "{effects:?}");
        // The page says it is there: kept.
        m.update(Action::WebAt { pane, url: file.clone() });
        assert_eq!(url(&m, pane), Some(file));
        // A path in the user's folder as a chat writes it: `~/…`.
        m.update(Action::SetTerminals { terminals: Vec::new(), home: Some("/Users/me".into()) });
        m.update(Action::WebAddressEdit { pane });
        m.update(Action::FieldEdit { edit: Edit::Insert(" ~/r/index.html".into()) });
        let effects = m.update(Action::InlineSubmit);
        assert!(
            effects.contains(&Effect::WebLoad { pane, url: "file:///Users/me/r/index.html".into() }),
            "{effects:?}"
        );
    }

    #[test]
    fn a_tilde_is_the_users_folder_only_as_a_paths_start() {
        let home = Some("/Users/me");
        assert_eq!(in_home("~/a b.html", home).as_deref(), Some("/Users/me/a b.html"));
        assert_eq!(in_home("~", home).as_deref(), Some("/Users/me"));
        assert_eq!(in_home("~bob/a.html", home).as_deref(), Some("~bob/a.html"));
        assert_eq!(in_home("example.com/~/a", home).as_deref(), Some("example.com/~/a"));
        // No absolute home: refused, never `https://~/a.html` or `https://example.org/a.html`.
        assert_eq!(in_home("~/a.html", None), None);
        assert_eq!(in_home("~/a.html", Some("example.org")), None);
        assert_eq!(in_home("example.com", None).as_deref(), Some("example.com"));
    }

    #[test]
    fn the_user_types_an_address_and_the_page_goes_there() {
        let mut m = Model::default();
        let pane = web(&mut m);
        // Its address clicked while another pane has the keys: the page has them after ↵.
        m.focused = m.panes.iter().find(|p| p.id != pane).map(|p| p.id);
        m.update(Action::WebAddressEdit { pane });
        assert_eq!(m.focused, Some(pane));
        // Never in the state: an address may carry a token.
        let state = serde_json::to_string(&m.inline_input).unwrap_or_default();
        assert!(!state.contains("example.com"), "{state}");
        assert!(m.field_hidden());
        assert_eq!(
            m.field().map(|(of, f)| (of, f.text().to_string())),
            Some(("address", "https://example.com/a".into()))
        );
        m.update(Action::FieldEdit { edit: Edit::Insert("example.org/b".into()) });
        let effects = m.update(Action::InlineSubmit);
        assert!(effects.contains(&Effect::WebLoad { pane, url: "https://example.org/b".into() }), "{effects:?}");
        assert_eq!(m.keyboard_web(), Some(pane));
        assert_eq!(url(&m, pane).as_deref(), Some("https://example.org/b"));
        assert!(m.inline_input.is_none());
        // Not an address: the field stays, nothing loads, the toast says why.
        m.update(Action::WebAddressEdit { pane });
        m.update(Action::FieldEdit { edit: Edit::Insert("javascript:alert(1)".into()) });
        assert_eq!(m.update(Action::InlineSubmit), [Effect::Notice { text: NOT_AN_ADDRESS.into() }]);
        assert!(m.field().is_some());
        // A copy from it keeps it open, the words typed so far too.
        m.update(Action::Copied {
            pane: None,
            verb: crate::clip::Verb::Copied,
            amount: Default::default(),
            range: None,
        });
        assert!(m.field().is_some());
        // Esc leaves it as it was.
        m.update(Action::InlineCancel);
        assert_eq!(url(&m, pane).as_deref(), Some("https://example.org/b"));
    }

    #[test]
    fn the_users_key_opens_a_web_pane_with_its_address_to_type() {
        let mut m = Model::default();
        let before = m.panes.len();
        let right = Action::WebNew { axis: Axis::Right };
        assert_eq!(m.refusal(&right, Origin::Socket), Some(USERS_ALONE));
        m.update(right.clone());
        assert_eq!(m.panes.len(), before + 1);
        let pane = m.focused.unwrap_or_default();
        assert_eq!(url(&m, pane).as_deref(), Some(""));
        assert_eq!(m.field().map(|(of, _)| of), Some("address"));
        m.update(Action::FieldEdit { edit: Edit::Insert("example.com".into()) });
        assert!(m.update(Action::InlineSubmit).contains(&Effect::WebLoad { pane, url: "https://example.com".into() }));
        // Again on the web pane: its address, no other pane.
        m.update(right);
        assert_eq!((m.panes.len(), m.field().map(|(of, _)| of)), (before + 1, Some("address")));
        m.update(Action::InlineCancel);
        // The picker's Web page on a web pane: a new pane, always.
        let items = vec![crate::model::PickItem::Web];
        m.update(Action::OpenPicker { axis: crate::layout::Axis::Right, new_tab: false, items });
        m.update(Action::PickerChoose { index: Some(0) });
        assert_eq!((m.panes.len(), m.field().map(|(of, _)| of)), (before + 2, Some("address")));
        m.update(Action::InlineCancel);
        // ⌘⇧B on a web pane: a page below it, not its address.
        let on = m.focused;
        m.update(Action::WebNew { axis: Axis::Down });
        let new = m.focused.unwrap_or_default();
        let below = |tree: &crate::layout::Node| on.is_some_and(|on| tree.is_split(on, new, Axis::Down, false));
        assert_eq!((m.panes.len(), m.layout.as_ref().is_some_and(below)), (before + 3, true));
        m.update(Action::InlineCancel);
        // ⌘⇧B on another pane: a web pane below it.
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let term = m.focused;
        m.update(Action::WebNew { axis: Axis::Down });
        let below = m.focused.unwrap_or_default();
        let split = |tree: &crate::layout::Node| term.is_some_and(|term| tree.is_split(term, below, Axis::Down, false));
        assert_eq!((m.panes.len(), m.layout.as_ref().is_some_and(split)), (before + 5, true));
        m.update(Action::InlineCancel);
    }

    #[test]
    fn cmd_l_is_the_focused_pages_address_and_the_conversations_elsewhere() {
        let mut m = Model::default();
        let pane = web(&mut m);
        m.update(Action::Focus { pane });
        let selected = |m: &Model| m.field().map(|(of, f)| (of, f.selected().to_string()));
        let key = |m: &mut Model| m.address_key(Origin::User).map(|action| m.update(action)).is_some();
        assert!(key(&mut m));
        assert_eq!(selected(&m), Some(("address", "https://example.com/a".into())));
        // Again, the words typed so far: kept, all selected.
        m.update(Action::FieldEdit { edit: Edit::Insert("example.org".into()) });
        assert_eq!(selected(&m), Some(("address", String::new())));
        assert!(key(&mut m));
        assert_eq!(selected(&m), Some(("address", "example.org".into())));
        m.update(Action::InlineCancel);
        // A client's is the conversation's, as before.
        assert_eq!(m.address_key(Origin::Socket), None);
        // Nor under a dialog, though the page keeps the focus.
        m.update(Action::CookieImportOpen { pane });
        assert!(m.cookie_import.is_some() && m.focused == Some(pane));
        assert_eq!(m.address_key(Origin::User), None);
        m.update(Action::CookieImportClose);
        assert!(m.address_key(Origin::User).is_some());
        // The key reference over the page, its DevTools or a terminal: not the address.
        m.update(Action::ToggleKeys);
        assert_eq!(m.address_key(Origin::User), None);
        m.update(Action::ToggleKeys);
        m.update(Action::WebTools { axis: Axis::Right });
        assert_eq!(m.address_key(Origin::User), None);
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        assert_eq!(m.address_key(Origin::User), None);
    }

    #[test]
    fn the_users_key_opens_a_web_pane_while_a_conversation_has_the_keys() {
        for axis in [Axis::Right, Axis::Down] {
            let mut m = Model::default();
            let talk = |m: &mut Model| {
                let task = crate::talk::Subject::Task(1);
                (m.talk, m.agents) =
                    (Some(crate::talk::Talk { task: task.clone(), open: true, keys: true }), vec![task]);
            };
            talk(&mut m);
            assert_eq!(m.mode(), crate::model::Mode::Talk);
            let before = m.panes.len();
            m.update(Action::WebNew { axis });
            let pane = m.focused.unwrap_or_default();
            assert_eq!((m.panes.len(), url(&m, pane).as_deref()), (before + 1, Some("")), "{axis:?}");
            assert_eq!(
                (m.field().map(|(of, _)| of), m.mode()),
                (Some("address"), crate::model::Mode::Inline),
                "{axis:?}"
            );
            // The keys stay with the page, not the conversation.
            m.update(Action::InlineCancel);
            assert_eq!(m.mode(), crate::model::Mode::Normal, "{axis:?}");
            // The conversation's keys again, a web pane focused: a new page, not that one's address.
            talk(&mut m);
            m.update(Action::WebNew { axis });
            assert_ne!(m.focused, Some(pane), "{axis:?}");
            assert_eq!((m.panes.len(), m.field().map(|(of, _)| of)), (before + 2, Some("address")), "{axis:?}");
            m.update(Action::InlineCancel);
            // Under the key reference: none.
            talk(&mut m);
            m.keys = true;
            m.update(Action::WebNew { axis });
            assert_eq!(m.panes.len(), before + 2, "{axis:?}");
        }
    }

    #[test]
    fn the_users_key_opens_a_pages_devtools_beside_it_once() {
        let mut m = Model::default();
        let page = web(&mut m);
        let tools = Kind::WebTools { of: page };
        assert_eq!(m.refusal(&Action::WebTools { axis: Axis::Down }, Origin::Socket), Some(USERS_ALONE));
        // The key reference has the keyboard: nothing opens under it.
        let before = m.panes.len();
        m.update(Action::ToggleKeys);
        m.update(Action::WebTools { axis: Axis::Down });
        m.update(Action::ToggleKeys);
        assert_eq!(m.panes.len(), before);
        m.update(Action::WebTools { axis: Axis::Down });
        let open = m.focused.unwrap_or_default();
        assert_eq!(m.pane(open).map(|p| &p.kind), Some(&tools));
        assert!(m.layout.as_ref().is_some_and(|tree| tree.is_split(page, open, Axis::Down, false)));
        // Its id only in the state: never the page's address.
        let state = serde_json::to_string(&m.pane(open).map(|p| &p.kind)).unwrap_or_default();
        assert_eq!(state, format!(r#"{{"type":"web_tools","of":{page}}}"#));
        // On DevTools: its page. On the page again: the DevTools open, no second.
        m.update(Action::WebTools { axis: Axis::Right });
        assert_eq!(m.focused, Some(page));
        m.update(Action::WebTools { axis: Axis::Right });
        assert_eq!((m.focused, m.panes.iter().filter(|p| p.kind == tools).count()), (Some(open), 1));
        // A page with no address yet, or no page: none.
        m.update(Action::WebNew { axis: Axis::Right });
        m.update(Action::InlineCancel);
        let before = m.panes.len();
        m.update(Action::WebTools { axis: Axis::Right });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::WebTools { axis: Axis::Right });
        assert_eq!(m.panes.len(), before + 1);
    }

    /// A web pane's ⋯ opens its own page's DevTools, right or below, also while another pane has
    /// the focus; open already: focused. A page with no address offers none.
    #[test]
    fn a_web_panes_dots_open_its_devtools_right_or_below() {
        use crate::row_menu::{Item, MenuOf};
        for (index, axis) in [(0, Axis::Right), (1, Axis::Down)] {
            let mut m = Model::default();
            let page = web(&mut m);
            m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
            assert_ne!(m.focused, Some(page));
            let row = MenuOf::Pane(page);
            assert_eq!(m.menu_items(&row)[index], Item::Devtools(axis));
            let choose = |m: &mut Model| {
                m.update(Action::RowMenu { row: row.clone(), dots: None, keys: false });
                m.update(Action::RowMenuChoose { index: Some(index) });
                m.focused.unwrap_or_default()
            };
            let open = choose(&mut m);
            assert_eq!(m.pane(open).map(|p| &p.kind), Some(&Kind::WebTools { of: page }));
            assert!(m.layout.as_ref().is_some_and(|tree| tree.is_split(page, open, axis, false)), "{axis:?}");
            let panes = m.panes.len();
            m.update(Action::Focus { pane: page });
            assert_eq!((choose(&mut m), m.panes.len()), (open, panes), "no second");
            // The sidebar's list had the keys, DevTools focused under it or not: they are DevTools'.
            for from in [page, open] {
                m.update(Action::Focus { pane: from });
                m.update(Action::FocusList);
                assert!(m.list.is_some());
                assert_eq!((choose(&mut m), m.keyboard_web()), (open, Some(open)), "from {from}");
            }
            m.update(Action::WebAt { pane: page, url: "about:blank".into() }.sent_by(Origin::System));
            assert_eq!(m.menu_items(&row), [Item::CookieImport, Item::ProfileRules]);
        }
    }

    #[test]
    fn the_users_pop_out_opens_the_page_in_the_browser() {
        let mut m = Model::default();
        let pane = web(&mut m);
        assert_eq!(m.refusal(&Action::WebPopOut { pane }, Origin::Socket), Some(USERS_ALONE));
        assert_eq!(m.update(Action::WebPopOut { pane }), [Effect::OpenWeb { url: "https://example.com/a".into() }]);
        assert!(matches!(m.pane(pane).map(|p| &p.kind), Some(Kind::Web { .. })), "the pane is kept");
        // A local file: by its path, decoded.
        m.update(Action::WebAt { pane, url: "file:///tmp/a%20b.html#x".into() }.sent_by(Origin::System));
        assert_eq!(m.update(Action::WebPopOut { pane }), [Effect::OpenFileInBrowser { path: "/tmp/a b.html".into() }]);
        // No address yet: nothing to open.
        m.update(Action::WebAt { pane, url: "about:blank".into() }.sent_by(Origin::System));
        assert_eq!(m.update(Action::WebPopOut { pane }), []);
    }

    #[test]
    fn a_pane_has_a_profile_of_its_own_and_a_new_page_takes_the_focused_ones() {
        assert_eq!(profile_name(" Work "), Some("work".into()));
        assert_eq!(profile_name("client-a_2"), Some("client-a_2".into()));
        for refused in ["", "default", "has space", "../x", "a/b", &"x".repeat(33)] {
            assert_eq!(profile_name(refused), None, "{refused}");
        }
        let profile = |m: &Model, pane: PaneId| match &m.pane(pane)?.kind {
            Kind::Web { profile, .. } => Some(profile.clone()),
            _ => None,
        };
        let mut m = Model::default();
        let pane = web(&mut m);
        assert_eq!(profile(&m, pane), Some(None));
        assert_eq!(m.refusal(&Action::WebProfile { pane, profile: None }, Origin::Socket), Some(USERS_ALONE));
        m.update(Action::WebProfile { pane, profile: Some("Work".into()) });
        assert_eq!(profile(&m, pane), Some(Some("work".into())));
        // Not a name: as it was. "default": the default one.
        m.update(Action::WebProfile { pane, profile: Some("not a name".into()) });
        assert_eq!(profile(&m, pane), Some(Some("work".into())));
        // A new page beside it (the picker's Web page, on it): the work profile too.
        let items = vec![crate::model::PickItem::Web];
        m.update(Action::OpenPicker { axis: crate::layout::Axis::Right, new_tab: false, items });
        m.update(Action::PickerChoose { index: Some(0) });
        m.update(Action::InlineCancel);
        let other = m.panes.iter().find(|p| p.id != pane && matches!(p.kind, Kind::Web { .. })).map(|p| p.id);
        assert_eq!(other.and_then(|id| profile(&m, id)), Some(Some("work".into())));
        m.update(Action::WebProfile { pane, profile: Some("default".into()) });
        assert_eq!(profile(&m, pane), Some(None));
        // Never in the state.
        let state = serde_json::to_string(&m.panes).unwrap_or_default();
        assert!(!state.contains("work"), "{state}");
    }

    #[test]
    fn the_webrtc_stop_and_a_crash_say_apart_what_stopped_the_page() {
        let webrtc = PageStop { end: RendererEnd::Exited(WEBRTC_EXIT) };
        assert!(webrtc.webrtc() && !webrtc.reloads());
        assert_eq!((webrtc.kind(), webrtc.title()), ("webrtc", "Stopped for safety"));
        assert!(webrtc.detail().contains("status 77"), "{}", webrtc.detail());
        // Any other end is a crash, which may be reloaded: another exit status too.
        for end in [
            RendererEnd::Exited(1),
            RendererEnd::Killed(9),
            RendererEnd::Crashed(11),
            RendererEnd::OutOfMemory,
            RendererEnd::NotLaunched,
            RendererEnd::Other(3),
        ] {
            let stop = PageStop { end };
            assert!(!stop.webrtc() && stop.reloads(), "{end:?}");
            assert_eq!((stop.kind(), stop.title()), ("crashed", "This page crashed"));
        }
        assert_eq!(PageStop { end: RendererEnd::Crashed(11) }.detail(), "Renderer crashed (signal 11)");
        assert_eq!(PageStop { end: RendererEnd::Exited(1) }.detail(), "Renderer exited with status 1");
        assert_eq!(PageStop { end: RendererEnd::Killed(9) }.detail(), "Renderer was killed (code 9)");
        assert!(PageStop { end: RendererEnd::Killed(3) }.detail().contains("bad message"));
        // Chromium on macOS gives the raw wait status: `_exit(77)` is 19712.
        assert_eq!(RendererEnd::exited(19712), RendererEnd::Exited(WEBRTC_EXIT));
        assert_eq!(RendererEnd::exited(77), RendererEnd::Exited(WEBRTC_EXIT));
        assert_eq!(RendererEnd::exited(1 << 8), RendererEnd::Exited(1));
        assert_eq!((RendererEnd::signal(0x80 | 11), RendererEnd::signal(9)), (11, 9));
    }

    #[test]
    fn a_clients_page_opens_in_a_web_pane_on_its_full_path_and_leaves_the_keyboard() {
        let mut m = Model::default();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let typing = m.focused;
        let open = Action::OpenPage { path: "/tmp/brief/index.html".into(), beside: None, owner: None, tab: false };
        assert_eq!(m.refusal(&open, Origin::Socket), None);
        m.update(open.clone().sent_by(Origin::Socket));
        // A plain web pane, its address the file's full path.
        let web = Kind::Web { url: "file:///tmp/brief/index.html".into(), profile: None };
        let id = m.panes.iter().find(|p| p.kind == web).map(|p| p.id).expect("a web pane");
        assert_eq!(m.focused, typing, "the keyboard stays");
        // Right of the focused pane: the last leaf.
        assert_eq!(m.layout.as_ref().map(|l| l.leaves().last().copied()), Some(Some(id)));
        // Again: the one pane, reloaded, no second.
        assert_eq!(
            m.update(open.sent_by(Origin::Socket)),
            [Effect::WebGo { pane: id, step: WebStep::Reload, user: false }]
        );
        assert_eq!(m.panes.iter().filter(|p| p.kind == web).count(), 1);
        // Chromium's address for it, escaped, at an anchor: still the one pane, reloaded.
        let cafe = Action::OpenPage { path: "/tmp/brief/café.html".into(), beside: None, owner: None, tab: false };
        m.update(cafe.clone().sent_by(Origin::Socket));
        let at = m.panes.iter().find(|p| matches!(&p.kind, Kind::Web { url, .. } if url.contains("caf"))).map(|p| p.id);
        let at = at.expect("its web pane");
        m.update(Action::WebAt { pane: at, url: "file:///tmp/brief/caf%C3%A9.html#two".into() });
        assert_eq!(
            m.update(cafe.sent_by(Origin::Socket)),
            [Effect::WebGo { pane: at, step: WebStep::Reload, user: false }]
        );
        // A relative path, beside a pane that is not there, or one in a workspace not on show: nothing.
        let hidden = m.focused;
        m.update(Action::WorkbookNew { uid: "00000000000000a1".into() });
        let panes = m.panes.len();
        m.update(
            Action::OpenPage { path: "index.html".into(), beside: None, owner: None, tab: false }
                .sent_by(Origin::Socket),
        );
        m.update(
            Action::OpenPage { path: "/tmp/b.html".into(), beside: Some(99), owner: None, tab: false }
                .sent_by(Origin::Socket),
        );
        m.update(
            Action::OpenPage { path: "/tmp/b.html".into(), beside: hidden, owner: None, tab: false }
                .sent_by(Origin::Socket),
        );
        assert_eq!(m.panes.len(), panes);
    }

    /// A machine's page is never a web pane's, whoever opens it: an agent, a chat's link, a typed address.
    #[test]
    fn a_machines_page_opens_sealed_whatever_opens_it() {
        assert_eq!(seal("1-0.html"), "1-0.sealed.html");
        assert!(sealed("/h/1-0.\u{17f}ealed.html") && !sealed("/h/1-0.html") && !sealed("/h/sealed.html"));
        let mut m = Model::default();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let typing = m.focused;
        let path = "/h/evidence/1/1-0.Sealed.HTML".to_string();
        let page = Page::Sealed { path: path.clone() };
        let open = Action::OpenPage { path: path.clone(), beside: None, owner: None, tab: false };
        m.update(open.clone().sent_by(Origin::Socket));
        let pane = m.page_pane(&page).expect("its page");
        assert_eq!(m.focused, typing, "the keyboard stays");
        assert_eq!(m.update(open.sent_by(Origin::Socket)), [], "the one pane, nothing loaded again");
        let link = |browser| Action::LinkOpen { url: path.clone(), pane: None, browser };
        assert_eq!(m.update(link(true)), [], "nor in the browser");
        m.update(link(false));
        assert_eq!((m.focused, m.panes.len()), (Some(pane), 2));
        m.update(Action::Close { pane: Some(pane) });
        m.update(link(false));
        assert!(m.page_pane(&page).is_some());
        assert_eq!(m.title_path(m.page_pane(&page).unwrap()), None, "no menu, so no browser");
        // The row of the call that opened it.
        let go = || {
            let opened = super::super::call_rows::Opened::File { path: path.clone(), page: true };
            Action::CallGo { go: super::super::call_rows::Go::Pane(opened) }
        };
        let panes = m.panes.len();
        m.update(go());
        assert_eq!((m.focused, m.panes.len()), (m.page_pane(&page), panes), "the one pane");
        m.update(Action::Close { pane: m.page_pane(&page) });
        m.update(go());
        assert!(m.page_pane(&page).is_some());
        let web = m.open(Kind::Web { url: String::new(), profile: None }, Axis::Right, None, &mut Vec::new());
        let mut effects = Vec::new();
        m.web_address_submit(web, &path, &mut effects);
        assert_eq!(effects, [Effect::Notice { text: SEALED_ELSEWHERE.into() }]);
        assert!(m.panes.iter().all(|p| !matches!(&p.kind, Kind::Web { url, .. } if !url.is_empty())));
    }

    #[test]
    fn only_the_users_reload_opens_a_crashed_page_again_never_the_webrtc_stop() {
        let mut m = Model::default();
        let web_pane = web(&mut m);
        let report = m.open(Kind::Page { page: Page::Report { task: 1 } }, Axis::Right, None, &mut Vec::new());
        let crashed = PageStop { end: RendererEnd::Crashed(11) };
        let webrtc = PageStop { end: RendererEnd::Exited(WEBRTC_EXIT) };
        for pane in [None, Some(report)] {
            assert_eq!(m.update(Action::PageReload { pane, stop: crashed }), [Effect::PageReload { pane }]);
            assert_eq!(m.update(Action::PageReload { pane, stop: webrtc }), [], "it would stop again");
            for origin in [Origin::Socket, Origin::System] {
                assert_eq!(m.refusal(&Action::PageReload { pane, stop: crashed }, origin), Some(USERS_ALONE));
            }
        }
        // Not a page of ours: a web pane reloads by its ↻.
        assert_eq!(m.update(Action::PageReload { pane: Some(web_pane), stop: crashed }), []);
    }

    #[test]
    fn only_the_user_steers_a_page_and_only_the_shell_says_where_it_went() {
        let mut m = Model::default();
        let pane = web(&mut m);
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&Action::WebAddressEdit { pane }, origin), Some(USERS_ALONE));
            assert_eq!(m.refusal(&Action::WebStep { pane, step: WebStep::Back }, origin), Some(USERS_ALONE));
        }
        assert_eq!(
            m.update(Action::WebStep { pane, step: WebStep::Back }),
            [Effect::WebGo { pane, step: WebStep::Back, user: true }]
        );
        assert_eq!(
            m.refusal(&Action::WebAt { pane, url: "https://x.example".into() }, Origin::Socket),
            Some(SHELLS_ALONE)
        );
        m.update(Action::WebAt { pane, url: "https://example.net/c".into() }.sent_by(Origin::System));
        assert_eq!(url(&m, pane).as_deref(), Some("https://example.net/c"));
        // An escaped address, as Chromium shows it.
        m.update(Action::WebAt { pane, url: "https://example.org/Q4%20report".into() }.sent_by(Origin::System));
        assert_eq!(url(&m, pane).as_deref(), Some("https://example.org/Q4%20report"));
        // A user and password before the host: taken out, the host the page is on kept.
        m.update(Action::WebAt { pane, url: "https://u:p@evil.example/x".into() }.sent_by(Origin::System));
        assert_eq!(url(&m, pane).as_deref(), Some("https://evil.example/x"));
        // Not a web address (a page's `about:blank`): none, never the page it left.
        m.update(Action::WebAt { pane, url: "about:blank".into() }.sent_by(Origin::System));
        assert_eq!(url(&m, pane).as_deref(), Some(""));
        // A client types in no address the user opened.
        m.update(Action::WebAddressEdit { pane });
        assert_eq!(m.refusal(&Action::FieldEdit { edit: Edit::Insert("x".into()) }, Origin::Socket), Some(USERS_ALONE));
    }
}
