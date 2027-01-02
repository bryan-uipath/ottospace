//! The conversation drawer's transcript as a page of ottospace's own (the web
//! build): the core's view of it (`ottospace_core::chat_page`), replies' markdown as the native
//! drawer parses it, pushed to the page as it changes, row by row; and what the page asks back.
//! The page is built into the app (`assets/conversation`), loads nothing, and speaks only through
//! the closed set `chat_page::ask` reads. Design: `docs/ai/web-conversation.md`.

use std::cell::RefMut;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use gpui::{
    AnyElement, Context, CursorStyle, Div, FontWeight, InteractiveElement, IntoElement, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, ScrollWheelEvent, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder as _, px,
};
use ottospace_core::chat_page::{self, Ask, CardAct, CopyOf, DispatchAct, Reach, Row, View};
use ottospace_core::edit::Edit;
use ottospace_core::links::Target;
use ottospace_core::model::chat::CardId;
use ottospace_core::model::dispatch_rows::run_of;
use ottospace_core::model::lanes::is_board;
use ottospace_core::model::start_picks::StartPick;
use ottospace_core::model::web::{PageStop, RendererEnd, WebStep};
use ottospace_core::model::{Kind, PaneId, chat};
use ottospace_core::row_menu::MenuOf;
use ottospace_core::talk::Subject;
use ottospace_core::transcript::{Transcript, notice_text};
use ottospace_core::{Action, Origin, theme};
use serde_json::{Value, json};

use crate::Workspace;
use crate::conversation::{Links, divider};
use crate::look::rgb;
use crate::markdown::{self, Block, Span};
use crate::ui;
use crate::web::{ChatHost, Pointer};

pub(crate) mod ask_slip;
pub(crate) mod city_card;
mod task_box;

/// Each token's value in the theme, by the variable `chat_page::css` names; its shadows' strength and its
/// tints' ink, as `look::veil` and `look::sheen`; and which scroll bars and fields the browser draws.
fn theme_values() -> impl Iterator<Item = (String, String)> {
    let tokens = theme::ALL.into_iter();
    let tokens = tokens.map(|token| (format!("--t-{token:?}"), format!("#{:06x}", crate::look::hex(token))));
    let (sheen, scheme) = if crate::look::theme().is_light() { ("black", "light") } else { ("white", "normal") };
    let shade = crate::look::veil().a.to_string();
    tokens.chain(
        [("--shade", shade), ("--sheen", sheen.into()), ("color-scheme", scheme.into())].map(|(k, v)| (k.into(), v)),
    )
}

/// The same for a page already open (`window.chatTheme`).
pub(crate) fn theme_json() -> Value {
    Value::Object(theme_values().map(|(name, value)| (name, value.into())).collect())
}

/// The page's colours, from the theme: the stylesheets write none of their own but veils and shadows.
fn theme_vars() -> String {
    let vars = [
        ("surface", theme::BACKGROUND),
        ("raised", theme::RAISED),
        ("overlay", theme::SELECTED),
        ("hover", theme::BORDER_STRONG),
        ("border", theme::BORDER),
        ("border-2", theme::BORDER_STRONG),
        ("fg", theme::TEXT),
        ("fg-2", theme::Token::TextSoft),
        ("muted", theme::MUTED),
        ("subtle", theme::Token::Subtle),
        ("brand-hi", theme::PRIMARY),
        ("run", theme::RUNNING),
        ("ok", theme::DONE),
        ("warn", theme::NEEDS_YOU),
        ("err", theme::ERROR),
        ("command", theme::COMMAND),
        ("app", theme::APP),
        ("merged", theme::MERGED),
    ];
    let values = theme_values().map(|(name, value)| format!("{name}:{value};"));
    values.chain(vars.map(|(name, token)| format!("--{name}:{};", chat_page::css(token)))).collect()
}

/// The page: its HTML with the mockup's look (`mockup.css`), its layout and its script,
/// one document, under a policy that loads nothing and runs only its own script and styles.
fn document(nonce: &str) -> String {
    include_str!("../assets/conversation/page.html")
        .replace("{{TOOL_ICONS}}", &tool_icons())
        .replace("{{THEME}}", &theme_vars())
        .replace("{{MOCKUP_CSS}}", include_str!("../assets/conversation/mockup.css"))
        .replace("{{PAGE_CSS}}", include_str!("../assets/conversation/page.css"))
        .replace("{{PAGE_JS}}", include_str!("../assets/conversation/page.js"))
        .replace("{{NONCE}}", nonce)
}

/// The app's tool icons (`assets/icons/tool-*.svg`) as the page's symbols, each by the page's name for it.
pub(crate) fn tool_icons() -> String {
    let named = |tool: &'static str| match tool {
        "agents" => "agent",
        "skills" => "skill",
        tool => tool,
    };
    let symbol = |tool| {
        let svg = gpui::AssetSource::load(&crate::Assets, &crate::dial::tool_icon(tool)).ok()??;
        let svg = std::str::from_utf8(&svg).ok()?.replace("#000", "currentColor");
        let drawn = svg.split_once('>')?.1.trim_end().strip_suffix("</svg>")?;
        Some(format!(r#"<symbol id="i-{}" viewBox="0 0 16 16">{drawn}</symbol>"#, named(tool)))
    };
    crate::dial::tools().filter_map(symbol).collect()
}

/// The page's one address: a `data:` URL of `document`, its nonce new for each run of the app.
pub(crate) fn url() -> &'static str {
    use base64::Engine;
    static URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    URL.get_or_init(|| {
        let nonce = crate::host_window::new_uid();
        format!("data:text/html;base64,{}", base64::engine::general_purpose::STANDARD.encode(document(&nonce)))
    })
}

/// The parts the page reports for the drawer and tests, never controls (no sneak label): the
/// header, the matrix, the open hover, the room for the native strip, the foot's open menu; a card, its
/// request, a Deny's words.
const PARTS: [&str; 10] = [
    "talk:head",
    "talk:matrix",
    "talk:spent",
    "talk:strip",
    "talk:menu",
    "talk:chat-card",
    "talk:chat-card-payload",
    "talk:deny-note",
    "talk:chat-ask",
    "talk:chat-ask-context",
];

/// How long a conversation's page has to paint it before its cover says it is loading.
const COVER_WAIT: std::time::Duration = std::time::Duration::from_secs(1);
/// And before it counts as stopped (`RendererEnd::Silent`): Reload.
const SILENT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// A test run holds the conversation's page, and Ask's, unopened while this file exists (`OTTOSPACE_E2E_PAGE_HOLD`).
pub(crate) fn page_held() -> bool {
    static HOLD: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    let hold = HOLD.get_or_init(|| {
        let test = std::env::var_os("OTTOSPACE_E2E").is_some();
        std::env::var_os("OTTOSPACE_E2E_PAGE_HOLD").filter(|_| test).map(Into::into)
    });
    hold.as_ref().is_some_and(|file| file.exists())
}

/// What the page was last sent, and what it said back.
#[derive(Default)]
pub(crate) struct Sent {
    /// The page loaded and asked for the view: before then, nothing is sent.
    ready: bool,
    /// Its header as a kept pane drew it, until swapped in heard a header press: a first click on
    /// Done is read against it (the shown one's may have none: over a sub-agent).
    kept_head: Option<chat_page::Head>,
    /// The card the app's frame drew, as it looked, when the user's last press went down on the page:
    /// that press answers it alone, though it may also have made a kept pane's page the shown one's.
    pressed_card: Option<(CardId, bool)>,
    /// What the view was made from last (`signature`): the same, and nothing is made or sent.
    signature: Option<u64>,
    key: String,
    /// Each row's JSON as sent, by id, and what they were made from (`signature`, no composer).
    rows: HashMap<u64, String>,
    rows_signature: Option<u64>,
    /// Each read picture as sent (`picture_json`), by path.
    pictures: HashMap<String, Option<Value>>,
    /// The draft as last pushed, and that push: a press, drag or caret the page measured on an
    /// older draft is refused (the text moved under it).
    draft: String,
    draft_at: u64,
    /// The composer's JSON as sent (`Foot`).
    foot: String,
    /// The header's JSON as sent (`Head`).
    head: String,
    /// The permission card's JSON as sent (`CardView`).
    card: String,
    /// The first push of the card on show as it looks now (`Chat::card_look`): drawn once that push is.
    carded: (u64, Option<(CardId, bool)>),
    /// What waits for the user, its JSON as sent (`FootRow`).
    asks: String,
    view: Option<View>,
    /// Each reply's links, in the order its page lists them, as of each of the last pushes (by
    /// revision): a click reads the ones the page drew, though the reply grew since.
    links: std::collections::VecDeque<(u64, HashMap<u64, Vec<Target>>)>,
    /// Where the page drew its controls (`Ask::Controls`).
    rects: Vec<(String, [f32; 4])>,
    /// Each push's number: the page says which it drew (`Ask::Drew`); the last it drew, and the
    /// push that began this conversation's view. Not drawn yet: its cover shows, never
    /// another conversation's page.
    serial: u64,
    drawn: u64,
    began: u64,
    /// The last push the page said it drew and when that was heard; the newest push a paint since
    /// showed (`chat_page_shown`).
    heard: Option<(u64, std::time::Instant)>,
    said: Option<std::time::Instant>,
    painted: u64,
    /// It painted this conversation at its size once: a resize after keeps its last frame, not the cover.
    fitted: bool,
    /// The conversation (its key) the page has not shown yet, and since when it is waited for:
    /// covered meanwhile (`chat_cover`), stopped after `SILENT_WAIT`.
    unshown: Option<(String, std::time::Instant)>,
    /// The transcript has a selection: ⌘C asks for it (`copy`, its serial).
    selection: bool,
    /// The user's last press was in the transcript, and nothing typed since: ⌘A is its.
    pressed: bool,
    /// Where the user's right press was: a link's menu opens there, never without one.
    menu_at: Option<gpui::Point<gpui::Pixels>>,
    copy: Option<u64>,
    /// The pasted images on show whose thumbnails were looked for, by id: true, sent.
    thumbs: HashMap<String, bool>,
    /// The new-task box's snapshots whose pictures the page has, by their id (`snapshot_crop`).
    snapshots: std::collections::HashSet<String>,
    /// The looks whose pictures the page has, by their entry's id.
    looks: std::collections::HashSet<u64>,
    /// The shelf's pictures looked for, by task and piece. Kept: a piece never changes.
    proof_thumbs: std::collections::HashSet<(ottospace_core::tasks::TaskId, u32)>,
    /// The parts of that copy heard so far (`Ask::Copied`), in order.
    copying: Vec<String>,
    /// How many parts that copy's first said it has.
    copy_of: usize,
    /// A key's echo on its way: when the key came, the push that carried its draft and when it was
    /// sent, when the page drew that. Each echo's time to the frame that shows it, in ms (`echoes`).
    keyed: Option<std::time::Instant>,
    echo: Option<u64>,
    pushed: Option<std::time::Instant>,
    drew: Option<std::time::Instant>,
    echoes: Vec<f32>,
    /// The page's frame times of the last scroll (`Ask::Frames`).
    frames: Option<(usize, f32, f32, f32)>,
    /// The page's group clicks read so far, by its count: it draws a group as clicked until a push
    /// says so, then as the push has it.
    clicks: u64,
    /// A push is asked for once this update is done (`chat_page_soon`).
    due: bool,
    /// The new-task box's page: its last push was the box open (not its idle line).
    box_open: bool,
}

impl Sent {
    /// Where the page drew `name` (`Ask::Controls`), from its top-left.
    pub(crate) fn rect(&self, name: &str) -> Option<[f32; 4]> {
        self.rects.iter().find(|(id, _)| id == name).map(|(_, at)| *at)
    }

    /// The cover over conversation `key`: whether it says it is loading, and whether the wait
    /// begins now. The page loading or pushed to meanwhile does not begin it anew.
    fn cover(&mut self, key: &str, shown: bool) -> (bool, bool) {
        if shown {
            self.unshown = None;
            return (false, false);
        }
        let begins = self.unshown.as_ref().is_none_or(|(of, _)| of != key);
        if begins {
            self.unshown = Some((key.to_string(), std::time::Instant::now()));
        }
        (self.loading(), begins)
    }

    /// Its cover says it is loading.
    pub(crate) fn loading(&self) -> bool {
        self.unshown.as_ref().is_some_and(|(_, since)| since.elapsed() >= COVER_WAIT)
    }

    /// It has not shown conversation `key` for so long that it counts as stopped.
    fn silent(&self, key: &str) -> bool {
        self.unshown.as_ref().is_some_and(|(of, _)| of == key) && self.waited_out()
    }

    /// What it was to show is waited for no longer (`SILENT_WAIT`).
    fn waited_out(&self) -> bool {
        self.unshown.as_ref().is_some_and(|(_, since)| since.elapsed() >= SILENT_WAIT)
    }

    /// The page loaded (again): all is sent anew, the wait for it going on; a silent one's begins anew.
    fn loaded(&mut self) {
        let unshown = self.unshown.take().filter(|(_, since)| since.elapsed() < SILENT_WAIT);
        *self = Sent { ready: true, unshown, ..Default::default() };
    }

    /// The drawer closed under the cover: the next conversation's wait begins anew.
    pub(crate) fn uncovered(&mut self) {
        self.unshown = None;
    }

    /// The page drew this conversation's view.
    fn shown(&self) -> bool {
        self.ready && self.painted >= self.began && self.painted > 0
    }

    /// The push `serial` shows `card`, as it looks now. `again`: the page draws all anew.
    fn show_card(&mut self, again: bool, card: Option<(CardId, bool)>) {
        if again || self.carded.1 != card {
            self.carded = (self.serial, card);
        }
    }

    /// The card on show as it looks now, once a paint showed it: a key answers only what the user can see.
    pub(crate) fn drawn_card(&self) -> Option<&(CardId, bool)> {
        self.carded.1.as_ref().filter(|_| self.painted >= self.carded.0)
    }

    /// The last press went down on a frame that drew `look`. Not used up: two quick clicks on a
    /// question's options both count.
    pub(crate) fn pressed_on(&self, look: &(CardId, bool)) -> bool {
        self.pressed_card.as_ref() == Some(look)
    }

    /// A key came: its echo is timed from now, unless one is on its way. One a second old is lost.
    pub(crate) fn keyed(&mut self, at: std::time::Instant) {
        if !timed() {
            return;
        }
        let stale = self.keyed.is_some_and(|was| at.duration_since(was).as_secs() >= 1);
        if self.keyed.is_none() || stale {
            (self.keyed, self.echo, self.pushed, self.drew) = (Some(at), None, None, None);
        }
    }
}

/// `blocks` as the page draws them; each link's target pushed to `links`, its number in the span;
/// a local picture as a `data:` URL (`src`), else its alt text.
fn blocks_json(blocks: &[Block], links: &mut Vec<Target>, src: &dyn Fn(&str) -> Option<Value>) -> Value {
    Value::Array(blocks.iter().map(|block| block_json(block, links, src)).collect())
}

/// Code's `text` in pieces, each with its colour (`marks`: sorted runs, in bytes) or none.
fn runs_json(text: &str, marks: &[crate::highlight::Mark]) -> Value {
    let (mut runs, mut at) = (Vec::new(), 0);
    for (range, token) in marks {
        runs.push(json!([text.get(at..range.start), null]));
        runs.push(json!([text.get(range.clone()), chat_page::css(crate::highlight::colour(*token))]));
        at = range.end;
    }
    runs.push(json!([text.get(at..), null]));
    Value::Array(runs)
}

fn spans_json(spans: &[Span], links: &mut Vec<Target>) -> Value {
    let span = |span: &Span, links: &mut Vec<Target>| {
        let mut out = json!({ "t": span.text });
        let style = span.style.look();
        for (key, on) in [("b", style.bold), ("i", style.italic), ("c", style.mono), ("s", span.style.strike)] {
            if on {
                out[key] = json!(true);
            }
        }
        if let Some(link) = &span.link {
            out["a"] = json!(links.len());
            out["raw"] = json!(link.raw);
            links.push(link.target.clone());
        }
        out
    };
    Value::Array(spans.iter().map(|s| span(s, links)).collect())
}

fn block_json(block: &Block, links: &mut Vec<Target>, src: &dyn Fn(&str) -> Option<Value>) -> Value {
    match block {
        Block::Para(spans) => json!({ "k": "p", "s": spans_json(spans, links) }),
        Block::Heading { level, spans, .. } => json!({ "k": "h", "l": level, "s": spans_json(spans, links) }),
        Block::Code { label, shown, more, marks, .. } => {
            json!({ "k": "code", "label": label, "runs": runs_json(shown, marks), "more": more })
        }
        Block::Quote { blocks, .. } => json!({ "k": "quote", "b": blocks_json(blocks, links, src) }),
        Block::List { start, items } => {
            let items: Vec<Value> = items
                .iter()
                .map(|item| json!({ "task": item.task, "b": blocks_json(&item.blocks, links, src) }))
                .collect();
            json!({ "k": "list", "start": start, "items": items })
        }
        Block::Table { align, rows, .. } => {
            let align: Vec<&str> = align
                .iter()
                .map(|a| match a {
                    markdown::Align::Left => "left",
                    markdown::Align::Center => "center",
                    markdown::Align::Right => "right",
                })
                .collect();
            let rows: Vec<Value> =
                rows.iter().map(|row| Value::Array(row.iter().map(|cell| spans_json(cell, links)).collect())).collect();
            json!({ "k": "table", "align": align, "rows": rows })
        }
        Block::Image { alt, path } => match src(path) {
            Some(picture) => json!({ "k": "img", "alt": alt, "pic": picture }),
            None => json!({ "k": "img", "alt": alt }),
        },
        Block::Rule => json!({ "k": "hr" }),
        Block::Footnotes(notes) => {
            let notes: Vec<Value> =
                notes.iter().map(|note| json!({ "n": note.n, "b": blocks_json(&note.blocks, links, src) })).collect();
            json!({ "k": "notes", "notes": notes })
        }
        Block::Cut { blocks } => json!({ "k": "cut", "blocks": blocks }),
    }
}

/// The most bytes of a picture sent to the page; a larger one is its alt text there.
const MAX_PICTURE: usize = 2 << 20;

/// A pasted image's thumbnail as a `data:` URL, any size a paste may be (`MAX_PASTED`); none for a
/// GIF, as the native chip.
fn image_thumb(image: &ottospace_core::tasks::Pasted) -> Option<String> {
    let mime = match image.kind() {
        "png" => "image/png",
        "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => return None,
    };
    let file = crate::conversation::image_file(&crate::config::images_dir()?, image)?;
    let bytes = std::fs::read(file).ok().filter(|bytes| bytes.len() as u64 <= crate::conversation::MAX_PASTED)?;
    Some(data_url(mime, &bytes))
}

/// The thumbnails of `images` not sent yet (`thumbs`: each looked for once), by id; a removed
/// image's forgotten, as the page forgets it. None: nothing new.
fn new_thumbs(thumbs: &mut HashMap<String, bool>, images: &[ottospace_core::tasks::Pasted]) -> Option<Value> {
    thumbs.retain(|id, _| images.iter().any(|image| image.id() == id));
    let mut new = serde_json::Map::new();
    for image in images {
        if thumbs.contains_key(image.id()) {
            continue;
        }
        let thumb = image_thumb(image);
        thumbs.insert(image.id().to_string(), thumb.is_some());
        if let Some(thumb) = thumb {
            new.insert(image.id().to_string(), json!(thumb));
        }
    }
    (!new.is_empty()).then_some(Value::Object(new))
}

/// What a press on a permission card's button does, as its key.
fn card_action(card: CardId, act: CardAct) -> Action {
    match act {
        CardAct::Allow => Action::TalkAnswer { card, allow: true },
        CardAct::Deny | CardAct::Send => Action::TalkAnswer { card, allow: false },
        CardAct::All => Action::TalkExpand { card },
        CardAct::Note => Action::TalkDenyNote { card },
    }
}

/// The shelf's pictures (a screenshot, a pair's two) not sent yet, each a `data:` URL by
/// `<task>:<n>`; one not a picture, or past `MAX_PICTURE`, is drawn as its glyph. None: nothing new.
fn new_proof_thumbs(
    sent: &mut std::collections::HashSet<(ottospace_core::tasks::TaskId, u32)>,
    model: &ottospace_core::Model,
    pictures: Vec<(ottospace_core::tasks::TaskId, u32)>,
) -> Option<Value> {
    let mut new = serde_json::Map::new();
    for (task, n) in pictures {
        if !sent.insert((task, n)) {
            continue;
        }
        // Its bytes say what it is, as a paste's do: a name is no proof.
        let thumb = crate::evidence::kept_copy(model, task, n).and_then(|file| {
            (std::fs::metadata(&file).ok()?.len() <= MAX_PICTURE as u64).then_some(())?;
            let bytes = std::fs::read(&file).ok()?;
            let media = crate::conversation::fitting(&bytes, MAX_PICTURE as u64)?;
            Some(data_url(media.mime(), &bytes))
        });
        if let Some(thumb) = thumb {
            new.insert(format!("{task}:{n}"), json!(thumb));
        }
    }
    (!new.is_empty()).then_some(Value::Object(new))
}

/// `bytes` as a `data:` URL of `mime`.
fn data_url(mime: &str, bytes: &[u8]) -> String {
    use base64::Engine;
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// The settings' `runner_activity`: what the runner did is a row of each turn's.
fn runner_activity() -> bool {
    crate::config::live().runner_activity.unwrap_or(true)
}

/// The id the page knows `row` by.
fn row_id(row: &Row) -> u64 {
    match row {
        Row::You { id, .. } | Row::Say { id, .. } | Row::Group { id, .. } | Row::Activity { id, .. } => *id,
        Row::Note { id, .. } | Row::Notice { id, .. } | Row::Uses { id, .. } => *id,
        Row::Acted { id, .. } | Row::Denied { id, .. } | Row::Answer { id, .. } => *id,
        Row::Call(call) => call.id,
        Row::Message(message) => message.id,
        Row::Board { id, .. } | Row::Rule { id, .. } => *id,
    }
}

impl Workspace {
    /// The images of `subject`'s message `id` (or its look's picture), if it has some.
    fn message_images_of(&self, subject: &Subject, id: u64) -> Option<Vec<chat_page::Picture>> {
        let t = self.page_transcript(subject)?.0;
        let item = t.items().find(|item| item.id == id)?;
        Some(chat_page::pictures(item, chat_page::captured(&self.model, subject, t).as_ref()))
            .filter(|images| !images.is_empty())
    }
}

/// A read picture as the page draws it: a `data:` URL, and its size as the native drawer's.
fn picture_json(image: &gpui::Image) -> Option<Value> {
    sized_json(image, MAX_PICTURE, crate::picture::MAX, crate::picture::shown)
}

/// A message's image as the page draws it under its words, made small (`read_page_thumb`), at the
/// native thumbnail's size.
fn thumb_json(image: &gpui::Image) -> Option<Value> {
    sized_json(image, usize::MAX, crate::picture::THUMB, crate::picture::thumb)
}

/// `image` as a `data:` URL of at most `most` bytes, drawn at `size` of its own (`or`: unread).
fn sized_json(image: &gpui::Image, most: usize, or: (f32, f32), size: fn(u32, u32) -> (f32, f32)) -> Option<Value> {
    if image.bytes.len() > most {
        return None;
    }
    let mime = match image.format {
        gpui::ImageFormat::Png => "image/png",
        gpui::ImageFormat::Jpeg => "image/jpeg",
        gpui::ImageFormat::Gif => "image/gif",
        gpui::ImageFormat::Webp => "image/webp",
        _ => return None,
    };
    let (w, h) = crate::picture::size(&image.bytes).map_or(or, |(w, h)| size(w, h));
    Some(json!({ "src": data_url(mime, &image.bytes), "w": w, "h": h, "anim": animated(image) }))
}

/// A GIF of two frames or more (a graphic control block, `21 F9 04`, each): it plays, so the page
/// keeps its frames coming while it shows. A still one, or another format, asks for none.
fn animated(image: &gpui::Image) -> bool {
    image.format == gpui::ImageFormat::Gif
        && image.bytes.windows(3).filter(|w| *w == [0x21, 0xF9, 0x04]).take(2).count() == 2
}

/// How many rows a patch sends (`chat_trace`).
fn changed_count(patch: &Value) -> usize {
    patch["rows"].as_object().map_or(0, |rows| rows.len())
}

/// Echoes are timed in a test run only (`drawer.page.echo`).
fn timed() -> bool {
    static TIMED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TIMED.get_or_init(|| std::env::var_os("OTTOSPACE_E2E").is_some())
}

/// The p50, p95 and longest of `times`, in ms, and how many.
fn spread(times: &[f32]) -> Value {
    if times.is_empty() {
        return Value::Null;
    }
    let mut sorted = times.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = |p: f32| sorted[((sorted.len() - 1) as f32 * p).round() as usize];
    json!({ "n": sorted.len(), "p50": at(0.5), "p95": at(0.95), "max": sorted[sorted.len() - 1] })
}

/// The way out while nothing draws a conversation.
const TERMINAL_HINT: &str = "Choose Terminal in the header to read this conversation in its CLI's own view.";
/// While it cannot switch (`Model::talk_switchable`): a turn runs, or a request waits.
const STOP_HINT: &str = "Stop its turn first (Stop, or esc) to choose Terminal in the header.";

/// What stands in a page's place: a title, what it means, the error, and its buttons.
fn page_notice(
    title: String,
    summary: impl IntoIterator<Item = String>,
    detail: String,
    buttons: impl IntoIterator<Item = gpui::Stateful<Div>>,
) -> Div {
    let line = |text: String, color: theme::Token| div().text_sm().text_color(rgb(color)).child(text);
    let detail =
        div().text_xs().font_family(crate::terminal::font_family()).text_color(rgb(theme::MUTED)).child(detail);
    div()
        .size_full()
        .p_4()
        .flex()
        .flex_col()
        .gap_2()
        .bg(rgb(theme::BACKGROUND))
        .child(line(title, theme::TEXT).font_weight(FontWeight::SEMIBOLD))
        .children(summary.into_iter().map(|text| line(text, theme::MUTED)))
        .child(detail)
        .child(div().pt_1().flex().gap_2().children(buttons))
}

impl Workspace {
    /// A page that stopped, in its place (`pane`; None: the drawer's), `subject` its conversation: what
    /// stopped it, what that means, the error, and Reload after a crash (`PageStop::reloads`).
    pub(crate) fn page_stop_body(
        &self,
        pane: Option<PaneId>,
        subject: Option<&Subject>,
        stop: PageStop,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("page-reload:{}", pane.map_or("talk".into(), |pane| pane.to_string()));
        // The shown conversation's own: a kept pane's has them once it is shown.
        let shown = subject.filter(|_| pane.is_none());
        // The conversation itself goes on: its transcript is the page's alone, the terminal its way out.
        let hint = shown.filter(|_| stop.webrtc()).and_then(|subject| self.terminal_hint(subject));
        let kept = if stop.reloads() { "Reload shows its request." } else { "Its request cannot be shown here." };
        let waiting = subject.and_then(|subject| self.waiting_words(subject, kept));
        let sends = shown.and_then(|subject| self.start_sends(subject));
        let reload = stop
            .reloads()
            .then(|| self.reload_button(id, cx, move |this, window, cx| this.page_reload_press(pane, window, cx)));
        let start = shown.and_then(|_| self.start_button(cx));
        let summary = [Some(stop.summary().to_string()), waiting, hint.map(Into::into), sends];
        page_notice(
            stop.title().into(),
            summary.into_iter().flatten(),
            stop.detail().into(),
            reload.into_iter().chain(start),
        )
        .id(("page-stop", pane.unwrap_or(0) as usize))
        .into_any_element()
    }

    /// A stopped page's Reload, by its control `id`.
    fn reload_button(
        &self,
        id: String,
        cx: &mut Context<Self>,
        press: impl Fn(&mut Self, &Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        ui::button(SharedString::from(id.clone()), ui::Button::Secondary("Reload".into()), ui::State::Rest)
            .child(self.controls.mark(id))
            // Not the pane's press: focusing a kept pane would move its page before the click.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
    }

    /// Starts ottospace again, where that may start Chromium.
    fn relaunch_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        ui::button("chromium-relaunch", ui::Button::Secondary("Relaunch Taloplex".into()), ui::State::Rest)
            .child(self.controls.mark("chromium-relaunch"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| this.relaunch(window, cx)))
    }

    /// A request waits in `subject`'s conversation, which nothing draws, of its agent or its call's
    /// others (each named); `then`: how to come to it.
    fn waiting_words(&self, subject: &Subject, then: &str) -> Option<String> {
        let who = self.model.waiting_agents(subject)?;
        Some(format!("{who} for your answer. {then}"))
    }

    /// How to read `subject` in its CLI's own view. None where it has none (a worker's, a call's).
    fn terminal_hint(&self, subject: &Subject) -> Option<&'static str> {
        let busy = self.model.chat(subject).is_some_and(|chat| chat.transcript.live && chat.transcript.busy());
        match self.model.talk_switchable() {
            true => Some(TERMINAL_HINT),
            false => (busy && !self.model.on_worker(subject)).then_some(STOP_HINT),
        }
    }

    /// The draft that Start agent sends (`Action::TalkStart`), shown before it does.
    fn start_sends(&self, subject: &Subject) -> Option<String> {
        let chat = self.model.chat(subject).filter(|chat| chat.transcript.preview)?;
        let draft = chat.draft.text().trim();
        (!draft.is_empty()).then(|| format!("Start agent sends what you wrote: {draft}"))
    }

    /// In `subject`'s conversation's place while Chromium, which draws it, does not run: `why`, and
    /// Relaunch if starting ottospace `again` may help.
    pub(crate) fn chromium_off_body(
        &self,
        subject: &Subject,
        why: &str,
        again: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let relaunch = again.then(|| self.relaunch_button(cx));
        let summary = [
            Some("It draws conversations and web pages. Agents run without it.".to_string()),
            self.waiting_words(subject, "A relaunch ends its turn; Resume session then goes on."),
            self.terminal_hint(subject).map(Into::into),
            self.start_sends(subject),
        ];
        let summary = summary.into_iter().flatten();
        // An agent starts, or goes on, without it.
        let buttons = relaunch.into_iter().chain(self.start_button(cx));
        page_notice("Chromium is not running".into(), summary, why.to_string(), buttons).into_any_element()
    }

    /// Picture `n` of reply `id`, as its click (its sneak label `chat-picture:<key>:<id>:<n>`).
    pub(crate) fn reply_picture(
        &mut self,
        subject: &Subject,
        id: u64,
        n: usize,
        cmd: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(blocks) = self.drawer.looks.get(subject).and_then(|look| look.blocks(id)) else { return };
        let mut all = Vec::new();
        crate::conversation::images(&blocks, &mut |path| all.push(path.to_string()));
        let pictures = self.shown_pictures(&blocks);
        if let Some(path) = all.get(n).filter(|path| pictures.contains(path)).cloned() {
            self.open_picture(&Links::Chat(subject.clone()), &path, &pictures, cmd, window, cx);
        }
    }

    /// Why the page at `pane` (None: the drawer's conversation) stopped, if it did.
    pub(crate) fn page_stop_at(&self, pane: Option<PaneId>) -> Option<PageStop> {
        match pane {
            None => self.web.chat_stopped(ChatHost::Talk).or_else(|| self.chat_page_silent()),
            Some(pane) if self.drawer.kept.borrow().contains_key(&pane) => self.kept_page_stop(pane),
            Some(pane) => self.web.stopped(pane),
        }
    }

    /// Why kept conversation pane `pane`'s page is not shown: its renderer ended, or it has not
    /// drawn in `SILENT_WAIT`.
    fn kept_page_stop(&self, pane: PaneId) -> Option<PageStop> {
        let host = ChatHost::Pane(pane);
        let silent = self.sent_at(host).is_some_and(|sent| sent.waited_out()) && !self.page_shown(host);
        self.web.chat_stopped(host).or(silent.then_some(PageStop { end: RendererEnd::Silent }))
    }

    /// The user's Reload (its click, its sneak label `page-reload:<pane|talk>`): of the stop there now.
    pub(crate) fn page_reload_press(&mut self, pane: Option<PaneId>, window: &Window, cx: &mut Context<Self>) {
        let Some(stop) = self.page_stop_at(pane) else { return };
        // A web page's is its ↻: its history stays.
        let web = pane.filter(|id| self.model.pane(*id).is_some_and(|p| matches!(p.kind, Kind::Web { .. })));
        let action = match web {
            Some(pane) => Action::WebStep { pane, step: WebStep::Reload },
            None => Action::PageReload { pane, stop },
        };
        drop(self.dispatch(action, self.input, window, cx));
    }

    /// The drawer's conversation's page has not drawn it in `SILENT_WAIT`: it never opened, or hangs.
    fn chat_page_silent(&self) -> Option<PageStop> {
        let key = crate::talk::key(&self.chat_page_held()?);
        let silent = self.drawer.page.borrow().silent(&key) && !self.chat_page_shown();
        silent.then_some(PageStop { end: RendererEnd::Silent })
    }

    /// Each page that stopped, for the socket: its pane (null: the drawer's conversation; `box`: the new-task box),
    /// `stop` (`webrtc`, `crashed`), whether Reload is offered, and how its renderer ended. Never its address.
    pub(crate) fn page_stops(&self) -> Value {
        // The drawer's conversation may be shown in its pane: that pane's.
        let talk = self.model.talk.as_ref().map(|talk| talk.task.clone());
        let shown = self
            .model
            .panes
            .iter()
            .find(|p| matches!(&p.kind, Kind::Conversation { subject } if Some(subject) == talk.as_ref()));
        let talk = self.page_stop_at(None).map(|stop| (shown.map(|p| p.id), stop));
        let kept = self.drawer.kept.borrow().keys().copied().collect::<Vec<_>>();
        let kept = kept.into_iter().filter_map(|pane| Some((Some(pane), self.kept_page_stop(pane)?)));
        let pages = self.model.panes.iter().filter_map(|p| Some((Some(p.id), self.web.stopped(p.id)?)));
        let stop = |(pane, stop): (Option<PaneId>, PageStop)| json!({ "pane": pane, "stop": stop.kind(), "reload": stop.reloads(), "end": stop.end });
        let mut stops: Vec<Value> = talk.into_iter().chain(kept).chain(pages).map(stop).collect();
        let boxed = self.box_page_stop();
        stops.extend(boxed.map(|s| json!({ "pane": "box", "stop": s.kind(), "reload": s.reloads(), "end": s.end })));
        Value::Array(stops)
    }

    /// The user's Reload (`Effect::PageReload`): the stopped page closes, and opens again at the
    /// next sync. A conversation's is told it all again.
    pub(crate) fn page_reload(&mut self, pane: Option<PaneId>, window: &Window, cx: &mut Context<Self>) {
        let host = match pane {
            None => ChatHost::Talk,
            Some(pane) if self.drawer.kept.borrow().contains_key(&pane) => ChatHost::Pane(pane),
            Some(pane) => {
                self.applet_reopened(pane, window, cx);
                return self.web.reopen(pane);
            }
        };
        self.page_open_again(host);
    }

    /// The page at `host` closes, and opens again at the next sync, told it all again.
    fn page_open_again(&self, host: ChatHost) {
        if let Some(mut sent) = self.sent_at(host) {
            *sent = Sent::default();
        }
        self.web.chat_close(host);
    }

    /// Chromium told which pages have not drawn what they were sent (`Pages::chat_await`).
    pub(crate) fn pages_await(&self) {
        for host in self.web.chat_hosts() {
            let shown = self.page_shown(host);
            let sent = self.sent_at(host).is_some_and(|sent| sent.ready && sent.serial > 0);
            self.web.chat_await(host, sent.then_some(shown));
        }
    }

    /// Each page Chromium stopped painting (`Pages::chat_lost`) opens again by itself, once: asking
    /// it again never helps. The wait for it goes on: one that offers Reload already is left.
    pub(crate) fn pages_lost(&mut self) {
        // A paint since the last render may have drawn it.
        self.pages_await();
        for host in self.web.chat_lost() {
            let unshown = self.sent_at(host).and_then(|sent| sent.unshown.clone());
            if unshown.as_ref().is_some_and(|(_, since)| since.elapsed() >= SILENT_WAIT) {
                continue;
            }
            self.page_reopens += 1;
            crate::event_log::event("page_lost", json!({ "page": host.kind() }));
            crate::chat_trace::mark("page_lost", || json!({ "page": host.kind() }));
            self.page_open_again(host);
            self.web.chat_again(host);
            if let Some(mut sent) = self.sent_at(host) {
                sent.unshown = unshown;
            }
        }
    }

    /// The kept conversation panes' pages for the socket (`snapshot`), each with its pane.
    pub(crate) fn chat_kept_snapshot(&self) -> Value {
        let kept = self.drawer.kept.borrow();
        let mut panes: Vec<_> = kept.iter().collect();
        panes.sort_by_key(|(pane, _)| **pane);
        let page = |(pane, sent): (&PaneId, &Sent)| {
            let at = self.cells.get(pane).map(|cell| cell.get().origin).unwrap_or_default();
            let mut page = snapshot(true, sent, [f32::from(at.x), f32::from(at.y)]);
            page["pane"] = json!(pane);
            // It painted its conversation since it was opened or swapped: no cover over it.
            page["shown"] = json!(sent.shown());
            page
        };
        Value::Array(panes.into_iter().map(page).collect())
    }

    /// The transcript is the page: Chromium runs (the web build).
    pub(crate) fn chat_page_on(&self) -> bool {
        self.web.running()
    }

    /// The conversation the drawer draws natively now, if the page should show it: a call's picked tab.
    pub(crate) fn chat_page_subject(&self) -> Option<Subject> {
        let subject = self.model.talk_lane()?;
        (self.chat_page_on() && self.is_native(&subject)).then_some(subject)
    }

    /// The conversation the page holds, warm while the drawer is closed: the drawer's, open or not.
    pub(crate) fn chat_page_held(&self) -> Option<Subject> {
        let subject = self.model.lane(&self.model.talk.as_ref()?.task);
        (self.chat_page_on() && self.is_native(&subject)).then_some(subject)
    }

    /// The page holds `subject`'s composer too, and the card waiting over it. From its first push,
    /// so its layout is the same once it shows.
    fn chat_page_foots(&self, subject: &Subject) -> bool {
        self.model.chat(subject).is_some() && self.chat_page_held().as_ref() == Some(subject)
    }

    /// The drawer lays `subject` out as the page with its composer: the page loaded and holds it,
    /// the drawer open on it. Until the page painted it (`Sent::shown`) its ground covers it.
    pub(crate) fn chat_page_placed(&self, subject: &Subject) -> bool {
        self.drawer.page.borrow().ready
            && self.web.chat_open(ChatHost::Talk)
            && self.chat_page_subject().as_ref() == Some(subject)
            && self.chat_page_foots(subject)
    }

    /// The page is where `subject` is drawn, though it may still load, or the drawer
    /// slide closed. Not once it stopped (`page_stop_body`).
    pub(crate) fn chat_page_draws(&self, subject: &Subject) -> bool {
        self.chat_page_foots(subject) && self.page_stop_at(None).is_none()
    }

    /// The page draws `subject`'s composer: placed, and on show.
    pub(crate) fn chat_page_footed(&self, subject: &Subject) -> bool {
        self.chat_page_placed(subject) && self.chat_page_shown()
    }

    /// The page painted the conversation it holds, at its size: it shows, its cover gone.
    pub(crate) fn chat_page_shown(&self) -> bool {
        self.page_shown(ChatHost::Talk)
    }

    /// The page at `host` painted the conversation it holds, at its size.
    fn page_shown(&self, host: ChatHost) -> bool {
        let Some(mut sent) = self.sent_at(host) else { return false };
        // A paint after the page said it drew a push shows that push.
        if let Some((serial, heard)) = sent.heard
            && self.web.chat_painted(host).is_some_and(|painted| painted > heard)
        {
            sent.painted = sent.painted.max(serial);
            sent.heard = None;
        }
        sent.fitted |= sent.shown() && self.web.chat_fits(host);
        sent.shown() && sent.fitted
    }

    /// What the page at `host` was sent: the shown conversation's, or a kept pane's.
    fn sent_at(&self, host: ChatHost) -> Option<RefMut<'_, Sent>> {
        match host {
            ChatHost::Talk => Some(self.drawer.page.borrow_mut()),
            ChatHost::Pane(pane) => RefMut::filter_map(self.drawer.kept.borrow_mut(), |kept| kept.get_mut(&pane)).ok(),
            ChatHost::Compose => Some(self.drawer.task_box.borrow_mut()),
            ChatHost::Ask => Some(self.ask.page.borrow_mut()),
            ChatHost::City => Some(self.city_card.page.borrow_mut()),
        }
    }

    /// The conversation panes on show but the shown conversation's, each drawn by a
    /// page of its own.
    fn chat_pages_kept(&self) -> Vec<(PaneId, Subject)> {
        if !self.chat_page_on() {
            return Vec::new();
        }
        let held = self.chat_page_held();
        let read: Vec<Subject> = self.model.talks_kept_read().into_iter().map(|(subject, ..)| subject).collect();
        let kept = self.model.talks_kept().into_iter().map(|(pane, subject)| (pane, self.model.lane(&subject)));
        // Read only while sessions are (`session_dirs`): else a page that never fills.
        let reads = crate::config::session_dirs().is_some();
        let drawn = |subject: &Subject| self.is_native(subject) || (reads && read.contains(subject));
        kept.filter(|(_, subject)| Some(subject) != held.as_ref() && drawn(subject)).collect()
    }

    /// What the page draws of `subject`: its transcript (a kept Terminal-view one's read from its
    /// file, `kept_transcript`), and its chat if that transcript is the chat's.
    fn page_transcript(&self, subject: &Subject) -> Option<(&Transcript, Option<&chat::Chat>)> {
        let t = self.model.kept_transcript(subject)?;
        Some((t, self.model.chat(subject).filter(|chat| std::ptr::eq(&chat.transcript, t))))
    }

    /// The shown conversation was a kept pane's: that page is its now, the old one that pane's.
    /// Before any push to the shown one's page, which would load it there anew.
    fn chat_talk_follows(&self) {
        let talk = self.chat_page_held().map(|subject| crate::talk::key(&subject));
        let Some(talk) = talk.filter(|talk| self.drawer.page.borrow().key != *talk) else { return };
        let mut kept = self.drawer.kept.borrow_mut();
        if let Some((pane, sent)) = kept.iter_mut().find(|(_, sent)| sent.key == talk) {
            let mut page = self.drawer.page.borrow_mut();
            std::mem::swap(&mut *page, sent);
            // Each shows once it painted its next push, which adds or drops the composer: never a
            // frame of the other's (the cover hides the shown one, the ground the kept one).
            // Each pushed again, even unchanged: its next paint shows it.
            for sent in [&mut *page, sent] {
                (sent.began, sent.signature, sent.unshown) = (sent.serial + 1, None, None);
            }
            page.kept_head = page.view.as_ref().and_then(|view| view.head.clone());
            self.web.chat_swap(ChatHost::Talk, ChatHost::Pane(*pane));
        }
    }

    /// One page for each kept conversation pane (`chat_pages_kept`), laid out at its pane's size.
    /// Focus moving between conversation panes, the shown conversation's page and a kept one trade
    /// places: each page stays with its conversation, drawn already.
    pub(crate) fn chat_kept_sync(&mut self) {
        let wanted = self.chat_pages_kept();
        self.chat_talk_follows();
        // A page whose pane shows it no more: to the pane on show holding its conversation, if that
        // has none, else closed. One whose pane holds another conversation now is reset by its push.
        let held: Vec<(PaneId, String)> =
            self.drawer.kept.borrow().iter().map(|(pane, sent)| (*pane, sent.key.clone())).collect();
        for (pane, key) in held {
            let to = wanted.iter().find(|(_, subject)| crate::talk::key(subject) == key).map(|(at, _)| *at);
            let mut kept = self.drawer.kept.borrow_mut();
            match to.filter(|to| *to != pane && !kept.contains_key(to)) {
                Some(to) => {
                    if let Some(sent) = kept.remove(&pane) {
                        kept.insert(to, sent);
                    }
                    self.web.chat_swap(ChatHost::Pane(pane), ChatHost::Pane(to));
                }
                None if wanted.iter().any(|(at, _)| *at == pane) => {}
                None => {
                    kept.remove(&pane);
                    self.web.chat_close(ChatHost::Pane(pane));
                }
            }
        }
        for (pane, _) in &wanted {
            let size = self.cells.get(pane).map(|cell| cell.get().size);
            let size = size.map(|size| (f32::from(size.width) as i32, f32::from(size.height) as i32));
            self.drawer.kept.borrow_mut().entry(*pane).or_default();
            self.web.chat_sync(ChatHost::Pane(*pane), true, true, size.filter(|(w, h)| *w > 0 && *h > 0));
        }
    }

    /// An action may have changed the conversation: the page told once this update is done, a
    /// burst of actions one push.
    pub(crate) fn chat_page_soon(&self, cx: &mut Context<Self>) {
        let mut sent = self.drawer.page.borrow_mut();
        if !sent.ready || std::mem::replace(&mut sent.due, true) {
            return;
        }
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            drop(this.update(cx, |this, _| {
                this.drawer.page.borrow_mut().due = false;
                this.chat_page_sync();
            }))
        });
    }

    /// The page told what changed in the conversation it holds, at once: not at the next frame.
    pub(crate) fn chat_page_sync(&self) {
        if let Some(subject) = self.chat_page_held() {
            self.chat_page_push(ChatHost::Talk, &subject);
        }
        for (pane, subject) in self.chat_pages_kept() {
            self.chat_page_push(ChatHost::Pane(pane), &subject);
        }
    }

    /// The page draws `subject`'s task header (mockup §7), from its first push: it holds the
    /// composer too, its own conversation (not a sub-agent's), not under the editor, not a watched
    /// session's (its banner stays native, over the transcript). A kept pane's page always draws its
    /// own: no native header is drawn there.
    fn chat_page_heads_held(&self, host: ChatHost, subject: &Subject) -> bool {
        if host != ChatHost::Talk {
            return self.page_transcript(subject).is_some();
        }
        let chat = self.model.chat(subject);
        let own =
            chat.is_some_and(|chat| chat.drilled().is_none() && !(chat.transcript.watched && !chat.transcript.live));
        own && !self.model.editor_shown() && self.chat_page_held().as_ref() == Some(subject)
    }

    /// The drawer lays `subject` out with the page's header, so the native one is not drawn above it
    /// (until the page painted, its cover has the header: `chat_cover`).
    pub(crate) fn chat_page_heads(&self, subject: &Subject) -> bool {
        self.chat_page_draws(subject) && self.chat_page_heads_held(ChatHost::Talk, subject)
    }

    /// The page at `host` lets the city behind its tab show (`city_behind`): its pane is see-through.
    fn chat_clear(&self, host: ChatHost, subject: &Subject) -> bool {
        match host {
            ChatHost::Talk => self.talk_clear(subject),
            ChatHost::Pane(pane) => self.model.pane_opacity(pane) < 1.,
            ChatHost::Compose | ChatHost::Ask | ChatHost::City => true,
        }
    }

    /// The context dot over the room the page's header left under it (`talk:strip`), once the page
    /// showed it: the native strip, not above the page.
    fn head_strip(&self, host: ChatHost, subject: &Subject, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let drawn = match host {
            ChatHost::Talk => self.chat_page_heads(subject) && self.chat_page_shown(),
            ChatHost::Pane(_) => self.page_shown(host),
            ChatHost::Compose | ChatHost::Ask | ChatHost::City => false,
        };
        if !drawn {
            return None;
        }
        let sent = self.sent_at(host)?;
        // The matrix's hover and the faces' list float over the strip: the native dot would cover them.
        let head = sent.view.as_ref().and_then(|view| view.head.as_ref());
        let list = head.and_then(|head| head.faces.as_ref()).is_some_and(|faces| faces.list.is_some());
        if sent.rect("talk:spent").is_some() || list {
            return None;
        }
        let [x, y, w, h] = sent.rect("talk:strip")?;
        let open = self.drawer.looks.get(subject).is_some_and(|look| look.context);
        // So does a foot chip's menu or the @ list, tall enough to reach it. Its list, opened, may
        // reach down to any.
        let foot = if open { f32::MAX } else { y + h };
        if sent.rect("talk:menu").is_some_and(|[_, top, ..]| top < foot) {
            return None;
        }
        // The list's room: from under the dot's own line down to the message box.
        const DOT: f32 = 28.;
        let room = sent.rect("talk:composer").map_or(f32::MAX, |[_, top, ..]| top - y - DOT);
        drop(sent);
        let added = self.model.chat(subject)?.added.clone()?;
        let dot = self.context_dot(subject, &crate::talk::key(subject), &added, room, cx);
        // Opened, its list drops over the transcript on the drawer's ground, as a menu does; shut,
        // over a city behind (`city_behind`), the header's own see-through ground.
        let strip = div().absolute().left(px(x)).top(px(y)).w(px(w)).min_h(px(h)).px_3().flex().items_center();
        let strip = strip.when(open || !self.chat_clear(host, subject), |d| d.bg(rgb(theme::BACKGROUND)));
        Some(strip.occlude().child(dot))
    }

    /// The header as the page draws it (`chat_page::Head`): the core's readout; the title, place
    /// and buttons decided as the native header decides them (`talk_header`).
    fn chat_page_head(&self, host: ChatHost, subject: &Subject) -> Option<chat_page::Head> {
        use chat_page::{Control, ControlLook};
        if !self.chat_page_heads_held(host, subject) {
            return None;
        }
        let (t, chat) = self.page_transcript(subject)?;
        // On every tab of a call the header is its task's; the tab's own: Stop, view, faces and context.
        let place = &self.model.hosted(subject);
        let unread = Transcript::default();
        let task_t = self.model.kept_transcript(place).unwrap_or(&unread);
        let lanes = self.model.lanes(place);
        let title = match place {
            Subject::Task(id) => self.model.tasks.get(*id)?.title.clone(),
            Subject::Session { runner, id } => self.model.session_title(runner, id),
        };
        let (title, prompt) = self.head_name(place, &title);
        let prompt = prompt.filter(|_| lanes.is_empty());
        let line = self.agent_line(place);
        // Not its running time: the line shows it, and a tip that changes each second is a push each second.
        let facts = line.facts.iter().filter(|(name, _)| *name != "Running");
        let facts: Vec<String> = facts.map(|(name, value)| format!("{name}: {value}")).collect();
        let tip = [vec![prompt.clone().unwrap_or_else(|| title.clone())], facts].concat().join("\n");
        let badge = self.mono_of(place).unwrap_or_else(|| ottospace_core::talk::monogram(&title));
        let mut controls = Vec::new();
        let control = |id, label: &str, kbd, tip: String, look| Control { id, label: label.into(), kbd, tip, look };
        if let Subject::Session { runner, id } = subject
            && self.model.session_listed(runner, id)
        {
            controls.push(control("talk-adopt", "Track", None, "Track as a task".into(), ControlLook::Plain));
            controls.push(control("talk-hide", "Hide", None, "Until it asks again".into(), ControlLook::Plain));
        }
        let buttons = self.model.finish(place).filter(|_| subject.task().is_some());
        if let Some(task) = buttons.and(place.task()).and_then(|id| self.model.tasks.get(id)) {
            let (label, tip) = (crate::finish::priority_label(task.priority), crate::finish::PRIORITY_TIP.into());
            controls.push(control("talk-priority", &label, None, tip, ControlLook::Plain));
        }
        if buttons.is_some_and(|b| b.snooze) {
            let tip = crate::finish::SNOOZE_TIP.into();
            controls.push(control("talk-snooze", crate::finish::SNOOZE, None, tip, ControlLook::Plain));
        }
        // Stop while a turn runs (esc), as the native header's.
        if self.model.call_stops(subject).is_some() {
            let tip = "Stop every agent in the call".into();
            controls.push(control("call-stop", "Stop", None, tip, ControlLook::Stop));
        }
        if self.model.turn_stops(subject) {
            let tip = "Stop this turn; the session goes on · esc".into();
            controls.push(control("chat-stop", "Stop", Some("esc"), tip, ControlLook::Stop));
        }
        if buttons.is_some_and(|b| b.cancel) {
            let tip = crate::finish::CANCEL_TIP.into();
            controls.push(control("talk-cancel", "Cancel", None, tip, ControlLook::Plain));
        }
        if let (Some(id), true) = (place.task(), buttons.is_some_and(|b| b.done)) {
            let key = self.model.key_finishes(id).then_some("⌘↵");
            controls.push(control("talk-done", "✓ Done", key, self.model.done_tip(id), ControlLook::Done));
        }
        if place.task().is_some() && subject.task().is_some() {
            controls.push(control("talk-more", "⋯", None, crate::finish::MORE_TIP.into(), ControlLook::Plain));
        }
        // To the second: its times and shares move once a second, so the head does too.
        let now = crate::now_ms() / 1000 * 1000;
        let collapsed = self.model.dial_collapsed(place);
        let mut readout = chat_page::readout(task_t, now, self.model.watched_ended(place));
        // The mediator waits: what a member does, or asks. `bob: cargo test -p auth`.
        if let Some((of, name)) = self.model.call_at_work(place)
            && let Some((t, _)) = self.page_transcript(&of)
        {
            let theirs = chat_page::readout(t, now, None);
            let status = chat_page::StatusLine {
                text: format!("{name}: {}", theirs.status.text),
                key: format!("{name}:{}", theirs.status.key),
                ..theirs.status
            };
            (readout.state, readout.dots, readout.status) = (theirs.state, theirs.dots, status);
        }
        let worker = self.model.worker_of(place);
        if let Some(worker) = self.model.away_worker(place) {
            chat_page::readout_away(&mut readout, &worker.name);
        }
        Some(chat_page::Head {
            readout,
            lanes,
            badge,
            number: place.task().map(ottospace_core::tasks::number),
            title,
            prompt,
            tip,
            place: self.head_place(place),
            machine: worker.map(|worker| chat_page::machine(worker, now)),
            controls,
            // None on a page read from its file: it says Chat, the view it is not in.
            view: (self.model.drawable(subject) && chat.is_some()).then(|| self.model.talk_switchable()),
            drawer: self.model.talk_pane(subject).is_none(),
            pulled: self.model.talk_pulled(),
            strip: chat.is_some_and(|chat| chat.added.is_some()),
            collapsed,
            // The page's own transcript's faces: a file's too; its list open only by its chat.
            faces: chat_page::faces(t, chat.is_some_and(|chat| chat.switcher), collapsed, now),
        })
    }

    /// Where `subject`'s agent works, as the header's place line says it: repository › path, its
    /// checkout's pull request and worktree (`talk_where`).
    fn head_place(&self, subject: &Subject) -> Option<chat_page::Place> {
        let dir = self.agent_dir(subject)?;
        let home = std::env::var("HOME").ok().filter(|home| !home.is_empty());
        let place = self.model.where_at(&dir, home.as_deref());
        // What the top row already says (repository, worktree, pull request) is not said again, as natively.
        let said = self.header_says_where(subject);
        let checkout = self.chat_checkout(subject).filter(|_| !said);
        // Its open pull request, else its merged one, drawn as merged.
        let open = checkout.as_deref().and_then(|path| self.model.checkout_pr(path));
        let merged = checkout.as_deref().and_then(|path| self.model.checkout_merged(path));
        let pr = open.or(merged).map(|pr| format!("#{}", pr.number));
        let (repo, branch) = if said { (None, None) } else { (place.repo, place.worktree) };
        Some(chat_page::Place { repo, path: place.path, pr, pr_merged: merged.is_some(), branch, full: place.full })
    }

    /// The composer as the page draws it (`chat_page::Foot`): its words and
    /// parts (`composer_words`); the queue and the brief, the core's. A kept pane's
    /// (`host` not `Talk`) is drawn unkeyed, its draft kept: a press focuses its pane.
    /// `subject`: who it writes to (`Model::addressed`), the shown conversation's agent but for a call's card.
    /// `subject`: whom it writes to. `tab`: the page's agent, whose model, effort and mode it picks.
    fn chat_page_foot(&self, host: ChatHost, subject: &Subject, tab: &Subject) -> Option<chat_page::Foot> {
        use ottospace_core::summary::Suggestion;
        let talk = host == ChatHost::Talk;
        let chat = if talk {
            self.model.chat(subject).filter(|_| self.chat_page_foots(&self.model.lane(&self.model.hosted(subject))))?
        } else {
            self.page_transcript(subject)?.1?
        };
        let t = &chat.transcript;
        let (mut placeholder, mut hint, ghost) = self.composer_words(subject, chat);
        // The Deny's words are the card's: the composer says nothing of them.
        if chat.deny {
            (placeholder, hint) = ("".into(), "");
        }
        let editing = self.model.edits(subject).then(|| "In the editor…".to_string());
        let open = self.model.draft_open(subject);
        // While a Deny's words are written in the card, the composer's draft is drawn as it is, unkeyed.
        let keyed = talk && !chat.deny && !chat.answers_other();
        let draft = (open && editing.is_none()).then(|| chat_page::Draft {
            said: self.dictate_said(crate::dictate::Spot::Reply).filter(|_| keyed),
            ..self.page_draft(&chat.draft, keyed)
        });
        let task = subject.task();
        let chips = match task.and_then(|id| self.model.suggestion(id)) {
            Some(Suggestion::Choices(choices, lit)) => choices
                .iter()
                .enumerate()
                .map(|(n, text)| chat_page::Chip { text: text.clone(), lit: lit == Some(n) })
                .collect(),
            _ => Vec::new(),
        };
        // Only while no turn runs, the queue's slot.
        let briefed = self.model.briefing().briefs && t.turn.is_none() && t.items().next().is_some();
        let brief = task.filter(|_| briefed).and_then(|id| chat_page::brief(&self.model, id));
        let handoff = task.and_then(|id| chat_page::handoff(&self.model, id));
        let line = self.agent_line(tab);
        // To everyone: no one model, effort or mode is its.
        let everyone = self.model.everyone(tab).is_some();
        let fact = |name: &str| line.facts.iter().find(|(of, _)| *of == name).map(|(_, value)| value.clone());
        let mode = fact("Mode").and_then(|mode| ottospace_core::talk::unasked(&mode)).map(str::to_string);
        let switch_mode = self.model.mode_chip(tab).filter(|_| talk && !everyone);
        let (restart, unset) = (self.model.restart_offered(subject), self.model.restart_unset(subject));
        let (resume, resuming) = (self.model.resume_offered(subject), self.model.resuming(subject));
        let offer = (restart || unset).then_some(chat_page::Offer { restart, unset, resume, resuming });
        let start_key = task.is_some_and(|id| self.model.key_starts(id));
        // As `start_button`: Stop is the header's.
        let start = match (self.model.composer_button(), self.model.talk_resumes()) {
            (Some(chat::Primary::Resume | chat::Primary::Start), Some(resumes)) if talk => {
                Some(crate::talk::start_words(resumes, start_key))
            }
            _ => None,
        };
        let to = self.model.addressed_words(subject);
        Some(chat_page::Foot {
            draft,
            placeholder: placeholder.to_string(),
            ghost,
            hint: hint.to_string(),
            editing,
            chips,
            queue: chat_page::queue(&self.model, chat),
            brief,
            handoff,
            images: chat.images.iter().map(|image| image.id().to_string()).collect(),
            model: fact("Model").filter(|_| !everyone).map(|on| self.model.model_chip(tab, &on)),
            switch: talk && self.model.talk_switch(tab),
            effort: self.model.effort_chip(tab).filter(|_| talk && !everyone),
            picks: self.start_chips(subject).into_iter().filter(|_| talk).collect(),
            to,
            mode: switch_mode.clone().or(mode),
            mode_switch: switch_mode.is_some(),
            bypass: line.bypass,
            mic: self.dictate_mic_state(crate::dictate::Spot::Reply).filter(|_| talk),
            comment: self.composer_comments(subject),
            comments: chat
                .images
                .iter()
                .filter(|image| image.is_comment())
                .map(|image| image.id().to_string())
                .collect(),
            start: start.map(|(label, _)| label.to_string()),
            start_tip: start.map(|(_, tip)| tip.to_string()),
            start_key,
            offer: offer.filter(|_| chat.drilled().is_none()),
            task: None,
            mention: chat_page::mentions(&self.model).filter(|_| keyed),
        })
    }

    /// The chips of a task not started (`Model::start_picks`).
    fn start_chips(&self, subject: &Subject) -> Vec<chat_page::StartChip> {
        let picks = subject.task().map(|id| self.model.start_picks(id)).unwrap_or_default();
        let chip = |(pick, label): (StartPick, String)| chat_page::StartChip {
            id: pick.control(),
            label,
            title: pick.title(),
            tip: pick.tip(),
        };
        picks.into_iter().map(chip).collect()
    }

    /// `field` as the page draws it; `keyed`: it may have the keyboard (the `talk` field has it).
    fn page_draft(&self, field: &ottospace_core::edit::Field, keyed: bool) -> chat_page::Draft {
        let (sel, u) = (field.selection(), |byte| field.utf16(byte));
        chat_page::Draft {
            text: field.text().to_string(),
            sel: [u(sel.start), u(sel.end)],
            caret: u(field.cursor()),
            marked: field.marked().map(|m| [u(m.start), u(m.end)]),
            keys: keyed && self.model.field().is_some_and(|(of, _)| of == "talk"),
            said: None,
        }
    }

    /// The permission card the page draws over `subject`'s composer: only with its composer.
    fn chat_page_card(&self, subject: &Subject, foot: bool, talk: bool) -> Option<chat_page::CardView> {
        let chat = self.model.chat(subject).filter(|_| foot)?;
        let front = chat.transcript.cards.front()?;
        // The whole request only once shown whole: a cut one's preview needs none.
        let ticket = front.ticket;
        let full = (front.cut && front.expanded).then(|| self.drawer.native.get(subject)?.full(ticket)).flatten();
        let note = chat.deny.then(|| self.page_draft(&chat.note, talk));
        chat_page::card(
            chat,
            full.as_deref(),
            note,
            self.model.can_deny_note(subject),
            self.repo_of(subject).as_deref(),
        )
        .map(|card| chat_page::CardView { who: self.model.asker(subject), ..card })
    }

    /// `subject`'s row with the user's last answer.
    fn win_of(&self, subject: &Subject) -> Option<(u64, chat_page::WinMark)> {
        let win = self.model.wins.last.as_ref().filter(|win| win.subject == *subject)?;
        Some((win.item, chat_page::WinMark::of(win, crate::now_ms())))
    }

    /// What the view of `subject` is made from: its rows' looks, what the user opened, the turn,
    /// the pictures read, and the composer as the page would draw it.
    fn signature(&self, subject: &Subject, still: bool, foot: &str) -> Option<u64> {
        let (t, chat) = self.page_transcript(subject)?;
        let look = self.drawer.looks.get(subject);
        let now = crate::now_ms();
        let mut ticking = false;
        let mut hasher = std::hash::DefaultHasher::new();
        crate::talk::key(subject).hash(&mut hasher);
        // The mark leaves this conversation once another's card is answered.
        self.win_of(subject).map(|(id, mark)| (id, mark.level, mark.count)).hash(&mut hasher);
        for item in t.items() {
            // Its revision: any change to its content, state or streaming (`Item::rev`), a replaced file's too.
            let opened = look.map(|look| (look.opened(item.id), look.row_open(item.id)));
            (item.id, item.rev, opened).hash(&mut hasher);
            // A message says where it is now, and its ends' names and colour as they are.
            if let Some(message) = chat_page::message_row(&self.model, subject, item) {
                (message.who, message.colour, message.status, message.goes).hash(&mut hasher);
            }
            // A call's row says how what it leads to stands.
            self.model.call_link(subject, item, None).hash(&mut hasher);
            // A call runs and its clock ticks: each second its row's and its group's time (`CallRow::time`).
            ticking |= !still && item.entry.took(now).is_some_and(|(_, running)| running);
        }
        let activity = runner_activity();
        for did in t.did().iter().filter(|_| activity) {
            (did.id, did.rev, look.is_some_and(|look| look.opened(did.id))).hash(&mut hasher);
        }
        // One that waits is docked, not a row (`held_at_foot`).
        chat_page::foot_rows(&self.model, subject).hash(&mut hasher);
        // A call's board: its posts, its clock.
        for (row, board) in subject.task().into_iter().flat_map(|task| self.model.call_boards(task)) {
            (board, look.is_some_and(|look| look.opened(row))).hash(&mut hasher);
        }
        // The blocks of what sent it its words.
        self.model.dispatch_rev(subject).hash(&mut hasher);
        // Its uses' rows open its audit while one is kept.
        subject.task().is_some_and(|task| self.model.audited(task)).hash(&mut hasher);
        let turn = t.turn.as_ref().map(|turn| (turn.since, turn.tool.clone(), turn.tokens));
        let verb = turn.as_ref().map(|(since, tool, _)| {
            ottospace_core::working::line(tool.as_deref(), *since, crate::now_ms(), crate::dial::calm())
        });
        self.model.away_words(subject, now).hash(&mut hasher);
        ticking.then_some(now / 1000).hash(&mut hasher);
        let all = self.drawer.thumbs.values().chain(self.drawer.page_thumbs.values());
        let read = all.filter(|thumb| matches!(thumb, crate::conversation::Thumb::Ready(_)));
        (
            t.dropped,
            t.said,
            turn,
            verb,
            (t.waiting().map(|(open, more)| (open.since, &open.label, more)), t.sleeping().map(|w| (w.at, &w.reason))),
            still,
            chat.and_then(|chat| chat.drilled()).map(|face| face.id.clone()),
            read.count(),
            foot,
        )
            .hash(&mut hasher);
        // A proof row says where its piece is now: a new piece, or a check, draws it again.
        if let Some(task) = subject.task() {
            let kept: Vec<u32> = self.model.evidence.of(task).map(|p| p.n).collect();
            let statuses = self.model.evidence.statuses(task).map(|pieces| format!("{pieces:?}"));
            (kept, statuses).hash(&mut hasher);
        }
        Some(hasher.finish())
    }

    /// Sends the page what changed in `subject`'s view since it was last sent: each row whose JSON
    /// differs, the order of all, the working line, the composer. Nothing while the page has not loaded.
    fn chat_page_push(&self, host: ChatHost, subject: &Subject) {
        if host == ChatHost::Talk {
            self.chat_talk_follows();
        }
        let still = self.working_still(subject);
        // Quiet the drawer's spinner and shimmer without hiding running calls' elapsed times.
        let quiet =
            host == ChatHost::Talk && (self.model.compose.is_some() || self.model.keyboard_terminal().is_some());
        // Whose composer and card dock: a call's member that asks shows on every tab.
        let to = &self.model.addressed(&self.model.hosted(subject));
        let foot = self.chat_page_foot(host, to, subject);
        let foot_json = serde_json::to_value(&foot).unwrap_or(Value::Null);
        let foot_text = foot_json.to_string();
        let head = self.chat_page_head(host, subject);
        let head_json = serde_json::to_value(&head).unwrap_or(Value::Null);
        let head_text = head_json.to_string();
        let talk = host == ChatHost::Talk;
        let card = self.chat_page_card(to, foot.is_some(), talk);
        let card_look = self.model.chat(to).filter(|_| foot.is_some()).and_then(|chat| chat.card_look());
        let card_json = serde_json::to_value(&card).unwrap_or(Value::Null);
        let ask = self
            .model
            .chat(to)
            .filter(|_| foot.is_some())
            .and_then(|chat| chat_page::ask_view(chat, &|field, keyed| self.page_draft(field, keyed && talk)))
            .map(|ask| chat_page::AskView {
                proof: to.task().and_then(|t| chat_page::card_shelf(&self.model, t)),
                who: self.model.asker(to),
                ..ask
            });
        let mut ask_json = serde_json::to_value(&ask).unwrap_or(Value::Null);
        // The question's markdown: the block that asks, and the context before it.
        if let Some(((context, asked), _)) = ask.as_ref().and_then(|a| self.asked(&a.id(), a.tab)) {
            (ask_json["context"], ask_json["asked"]) = (context, asked);
        }
        let menu = foot.as_ref().filter(|_| talk).and_then(|_| chat_page::model_menu(&self.model, subject));
        let menu_json = serde_json::to_value(&menu).unwrap_or(Value::Null);
        let card_text = format!("{card_json}{ask_json}{menu_json}");
        let clear = self.chat_clear(host, subject);
        let signature = self.signature(subject, still, &format!("{foot_text}{head_text}{card_text}{clear}{quiet}"));
        let rows_signature = self.signature(subject, still, "");
        let Some(mut sent) = self.sent_at(host) else { return };
        if !sent.ready || signature.is_none() || sent.signature == signature {
            return;
        }
        crate::chat_trace::mark("push_begin", || json!({}));
        let Some((transcript, chat)) = self.page_transcript(subject) else { return };
        let look = self.drawer.looks.get(subject);
        let repo = self.repo_of(subject);
        let drilled = chat.and_then(|chat| chat.drilled()).map(|face| face.id.clone());
        let (group_open, row_open) =
            (|id: u64| look.is_some_and(|look| look.opened(id)), |id: u64| look.is_some_and(|look| look.row_open(id)));
        let away = self.model.away_words(subject, crate::now_ms());
        let seen = chat_page::Look {
            group_open: &group_open,
            row_open: &row_open,
            drilled: drilled.as_deref(),
            repo: repo.as_deref(),
            place: repo.as_deref().and_then(|repo| self.model.memory_place(repo)),
            elsewhere: self.model.on_worker(subject),
            now: crate::now_ms(),
            calm: crate::dial::calm(),
            still,
            activity: runner_activity(),
            audited: subject.task().is_some_and(|task| self.model.audited(task)),
            win: self.win_of(subject),
            away: away.as_ref().map(|(said, since)| (said.as_str(), *since)),
        };
        let key = crate::talk::key(subject);
        let reset = sent.key != key;
        // Rows unchanged (a key): the last push's, kept.
        let rows = match sent.view.take() {
            Some(last) if !reset && sent.rows_signature == rows_signature => last.rows,
            _ => {
                let mut rows = chat_page::rows(transcript, &seen);
                // Each `task_evidence` call's piece: its row draws as proof.
                let message = |item| chat_page::message_row(&self.model, subject, item);
                let mut messages: Vec<_> = transcript.items().filter_map(message).collect();
                let proofs = subject.task().map(|task| chat_page::proof_rows(&self.model, task, transcript));
                // Each call whose row leads somewhere.
                let row = |item: &ottospace_core::transcript::Item| {
                    Some((item.id, self.model.call_link(subject, item, repo.as_deref())?))
                };
                let links: Vec<_> = transcript.items().filter_map(row).collect();
                let captured = chat_page::captured(&self.model, subject, transcript);
                for row in &mut rows {
                    let id = row_id(row);
                    // The task's first message: its captures under it too.
                    if let Row::You { images, .. } = row
                        && let Some((_, captures)) = captured.as_ref().filter(|(at, _)| *at == id)
                    {
                        images.extend(captures.iter().cloned());
                    }
                    // An agent's message, sent or received: its row is the message.
                    if let Some(at) = messages.iter().position(|message| message.id == id) {
                        *row = Row::Message(messages.swap_remove(at));
                    }
                    if let Row::Call(call) = row {
                        let proof = proofs.iter().flatten().find(|(id, _)| *id == call.id);
                        call.proof = proof.map(|(_, proof)| proof.clone());
                        call.link = links.iter().find(|(id, _)| *id == call.id).map(|(_, row)| row.clone());
                    }
                }
                // What waits for the user is docked over the composer alone.
                let held =
                    |item: &&ottospace_core::transcript::Item| chat_page::held_at_foot(&self.model, subject, item);
                let held: Vec<u64> = transcript.items().filter(held).map(|item| item.id).collect();
                rows.retain(|row| !held.contains(&row_id(row)));
                self.model.lane_rows(subject, |row| look.is_some_and(|look| look.opened(row)), &mut rows);
                self.model.dispatch_rows(subject, transcript, &mut rows);
                rows
            }
        };
        let mut view = chat_page::around(transcript, &seen, rows);
        // Where the app draws the composer, it docks them too (`asks_dock`).
        if !talk || self.chat_page_foots(subject) {
            view.asks = chat_page::foot_rows(&self.model, subject);
        }
        view.foot = foot;
        view.head = head;
        view.card = card;
        view.ask = ask;
        view.menu = menu;
        crate::chat_trace::mark("push_view", || json!({ "rows": view.rows.len() }));
        if reset {
            sent.rows.clear();
            sent.links.clear();
            sent.foot.clear();
            sent.head.clear();
            sent.card.clear();
            sent.asks.clear();
            sent.pictures.clear();
            sent.thumbs.clear();
            sent.looks.clear();
            (sent.pressed, sent.menu_at, sent.pressed_card) = (false, None, None);
        }
        let mut looks = None;
        let mut changed = serde_json::Map::new();
        let order: Vec<u64> = view.rows.iter().map(row_id).collect();
        // A key changes the composer alone: the rows (their pictures too) are not made again.
        if reset || sent.rows_signature != rows_signature {
            let mut links = HashMap::new();
            for row in &view.rows {
                let value = self.row_json(subject, row, chat.is_some(), &mut links, &mut sent.pictures);
                let text = value.to_string();
                if sent.rows.get(&row_id(row)) != Some(&text) {
                    changed.insert(row_id(row).to_string(), value);
                    sent.rows.insert(row_id(row), text);
                }
            }
            sent.rows.retain(|id, _| order.contains(id));
            looks = self.new_looks(&mut sent.looks, &view.rows);
            // The last few revisions': a click on the page is a frame or two behind. A clock's push
            // keeps its revision's.
            if sent.links.back().is_none_or(|(at, _)| *at != view.revision) {
                if sent.links.len() == 16 {
                    sent.links.pop_front();
                }
                sent.links.push_back((view.revision, links));
            }
            sent.rows_signature = rows_signature;
        }
        sent.serial += 1;
        if reset {
            (sent.began, sent.fitted) = (sent.serial, false);
        }
        let mut patch = json!({
            "key": key,
            "revision": view.revision,
            "reset": reset,
            "serial": sent.serial,
            "order": order,
            "rows": changed,
            "working": view.working,
            "said": view.said,
            "still": view.still || quiet,
            "quiet": quiet,
            "clear": clear,
            "calm": crate::dial::calm(),
            "dropped": view.dropped,
            "clicks": sent.clicks,
            // A kept pane's: its header's Done acts on the press, which also focuses its pane.
            "kept": host != ChatHost::Talk,
        });
        if let Some(looks) = looks {
            patch["looks"] = looks;
        }
        // The pasted images' thumbnails, each looked for once, as the native chips' (`image_chips`);
        // a removed image's forgotten, as the page forgets it.
        // No composer (a kept pane's page): the page forgets them all, so they are sent again with one.
        let images = match self.model.chat(to).filter(|_| chat.is_some()) {
            Some(chat) if !foot_json.is_null() => &chat.images[..],
            _ => &[][..],
        };
        if let Some(thumbs) = new_thumbs(&mut sent.thumbs, images) {
            patch["thumbs"] = thumbs;
        }
        // The shelf's pictures and the proof rows'.
        let screenshot = ottospace_core::evidence::Kind::Screenshot;
        let shelf = view.foot.as_ref().and_then(|foot| foot.brief.as_ref()).and_then(|b| b.shelf.as_ref());
        let card = view.ask.as_ref().and_then(|ask| ask.proof.as_ref());
        let tiles = shelf.into_iter().chain(card).flat_map(|shelf| &shelf.tiles).filter(|t| t.kind == screenshot);
        // The shelf and the card may be another agent's of the call: each picture by its own task.
        let tiles = tiles.flat_map(|t| t.before.into_iter().chain([t.n])).filter_map(|n| Some((to.task()?, n)));
        let mut pictures: Vec<_> = tiles.collect();
        pictures.extend(view.rows.iter().filter_map(|row| match row {
            Row::Call(call) => {
                call.proof.as_ref().filter(|p| p.kind == screenshot).and_then(|p| Some((subject.task()?, p.n)))
            }
            _ => None,
        }));
        if let Some(thumbs) = new_proof_thumbs(&mut sent.proof_thumbs, &self.model, pictures) {
            patch["proof_thumbs"] = thumbs;
        }
        if sent.head != head_text {
            patch["head"] = head_json;
            sent.head = head_text;
        }
        let asks_json = serde_json::to_value(&view.asks).unwrap_or(Value::Null);
        let asks_text = asks_json.to_string();
        if sent.asks != asks_text {
            patch["asks"] = asks_json;
            sent.asks = asks_text;
        }
        sent.show_card(reset, card_look);
        if sent.card != card_text {
            patch["card"] = card_json;
            patch["ask"] = ask_json;
            patch["menu"] = menu_json;
            sent.card = card_text;
        }
        if sent.foot != foot_text {
            // Its text and caret, not who has the keys: a press on it as it takes them still lands.
            let mut draft = foot_json["draft"].clone();
            draft.as_object_mut().map(|d| d.remove("keys"));
            let draft = draft.to_string();
            if sent.draft != draft {
                (sent.draft, sent.draft_at) = (draft, sent.serial);
            }
            patch["foot"] = foot_json;
            sent.foot = foot_text;
            // A key's echo rides on this push.
            if sent.keyed.is_some() && sent.echo.is_none() {
                (sent.echo, sent.pushed) = (Some(sent.serial), Some(std::time::Instant::now()));
            }
        }
        (sent.key, sent.signature, sent.view) = (key, signature, Some(view));
        drop(sent);
        let mut script = format!("window.chat({patch})");
        // Measuring: the app's time as it sends, a bound on the page clock's offset (`chat_trace`).
        if crate::chat_trace::on() {
            script = format!("window.__sent = {}; {script}", crate::chat_trace::now_us());
        }
        crate::chat_trace::mark("push_json", || json!({ "bytes": script.len(), "changed": changed_count(&patch) }));
        self.web.chat_run(host, &script);
        crate::chat_trace::mark("push_sent", || json!({}));
        self.web.chat_frame(host);
    }

    /// A look's picture made small, once it is read.
    fn look_thumb(&self, look: &ottospace_core::transcript::LookPicture) -> Option<&gpui::Image> {
        let path = crate::conversation::message_image(&chat_page::Picture::Pasted(look.image.clone()))?;
        match self.drawer.page_thumbs.get(&path)? {
            crate::conversation::Thumb::Ready(read) => Some(read),
            _ => None,
        }
    }

    /// The looks' pictures the page has not (`new`, by id) and all it keeps (`ids`). Each is sent
    /// once: a run's row is sent again at every use. None: nothing changed.
    fn new_looks(&self, sent: &mut std::collections::HashSet<u64>, rows: &[Row]) -> Option<Value> {
        let looks = rows.iter().flat_map(|row| match row {
            Row::Uses { looks, .. } => looks.as_slice(),
            _ => &[],
        });
        let read: HashMap<u64, &gpui::Image> =
            looks.filter_map(|look| Some((look.id, self.look_thumb(look)?))).collect();
        let had = sent.len();
        sent.retain(|id| read.contains_key(id));
        let gone = sent.len() < had;
        let mut new = serde_json::Map::new();
        for (id, image) in read {
            if sent.insert(id) {
                new.insert(id.to_string(), thumb_json(image).unwrap_or(Value::Null));
            }
        }
        (gone || !new.is_empty()).then(|| json!({ "new": new, "ids": sent }))
    }

    /// Question `tab` of card `id`, if first, as the page draws it: its context and
    /// the block that asks (null: plain, as its title), and their links in that order. No picture is read.
    fn asked(&self, id: &CardId, tab: usize) -> Option<((Value, Value), Vec<Target>)> {
        let chat = self.model.chat(&id.of).filter(|chat| chat.run == id.run)?;
        let card = chat.transcript.cards.front().filter(|card| card.ticket == id.ticket)?;
        let (context, asked) =
            crate::conversation::question_blocks(card.ask.as_ref()?.questions.get(tab)?.question.text());
        let mut links = Vec::new();
        let context = blocks_json(&context, &mut links, &|_| None);
        let asked = match asked {
            Some(asked) => blocks_json(std::slice::from_ref(&asked), &mut links, &|_| None),
            None => Value::Null,
        };
        Some(((context, asked), links))
    }

    /// `row` as the page draws it, by its id: a reply's markdown parsed as the native drawer's, a
    /// notice's fixed words.
    fn row_json(
        &self,
        subject: &Subject,
        row: &Row,
        own: bool,
        links: &mut HashMap<u64, Vec<Target>>,
        pictures: &mut HashMap<String, Option<Value>>,
    ) -> Value {
        let mut value = serde_json::to_value(row).unwrap_or(Value::Null);
        match row {
            Row::Say { id, text, .. } => {
                // The native parse is the chat's rows' (`own`): a file's rows have other ids.
                let parsed = self.drawer.looks.get(subject).filter(|_| own).and_then(|look| look.blocks(*id));
                let blocks = parsed.unwrap_or_else(|| std::rc::Rc::new(markdown::parse(text, None)));
                let mut targets = Vec::new();
                // Each read picture encoded once (`pictures`): not again for every push.
                let mut read = Vec::new();
                crate::conversation::images(&blocks, &mut |path| read.push(path.to_string()));
                for path in read {
                    if let Some(crate::conversation::Thumb::Ready(image)) = self.drawer.thumbs.get(&path) {
                        pictures.entry(path).or_insert_with(|| picture_json(image));
                    }
                }
                let src = |path: &str| pictures.get(path).cloned().flatten();
                value["blocks"] = blocks_json(&blocks, &mut targets, &src);
                links.insert(*id, targets);
                // The words are in the blocks.
                value.as_object_mut().map(|row| row.remove("text"));
            }
            // Each image under its words, by its place: null until it is read (the page draws its number);
            // a capture not read, false (nothing drawn: it may have no picture).
            Row::You { images, .. } if !images.is_empty() => {
                let pics: Vec<Value> = images
                    .iter()
                    .map(|image| {
                        let unread =
                            if matches!(image, chat_page::Picture::Pasted(_)) { Value::Null } else { json!(false) };
                        let Some(path) = crate::conversation::message_image(image) else { return unread };
                        // A capture once its click can show it: its big picture is read apart.
                        let big = matches!(self.drawer.thumbs.get(&path), Some(crate::conversation::Thumb::Ready(_)));
                        if !big && !unread.is_null() {
                            return unread;
                        }
                        let Some(crate::conversation::Thumb::Ready(read)) = self.drawer.page_thumbs.get(&path) else {
                            return unread;
                        };
                        pictures.entry(path).or_insert_with(|| thumb_json(read)).clone().unwrap_or(Value::Null)
                    })
                    .collect();
                if pics.iter().any(|pic| *pic != json!(false)) {
                    value["pics"] = json!(pics);
                }
            }
            // Each post's words as a reply's: their links numbered over the whole board.
            Row::Board { id, board, .. } => {
                let mut targets = Vec::new();
                for (n, post) in board.posts.iter().enumerate() {
                    let blocks = markdown::parse(&post.text, None);
                    value["posts"][n]["blocks"] = blocks_json(&blocks, &mut targets, &|_| None);
                    // The page shows its start, and Show all.
                    value["posts"][n]["long"] = json!(post.text.len() > 900 || post.text.lines().count() > 12);
                    value["posts"][n].as_object_mut().map(|post| post.remove("text"));
                }
                links.insert(*id, targets);
            }
            // Whether each look's picture is read: the row is drawn again as it comes (`new_looks`).
            Row::Uses { looks, .. } => {
                for (n, look) in looks.iter().enumerate() {
                    value["looks"][n]["read"] = json!(self.look_thumb(look).is_some());
                }
            }
            // A divider says one word on a rule; another notice, its sentence.
            Row::Notice { notice, .. } => {
                let word = divider(notice).map(|(word, _)| word);
                value["text"] = json!(word.map_or_else(|| notice_text(notice), str::to_string));
                value["divider"] = json!(word.is_some());
                // A move to another machine stands out: whose words follow changes there.
                if let ottospace_core::transcript::Notice::Move { stage, .. } = notice {
                    value["move"] = json!(stage);
                }
            }
            _ => {}
        }
        value
    }

    /// The page in the drawer, in place of the native rows (and, `chat_page_footed`, the composer),
    /// with the pointer handed to it (only the user's hand). None while it is not open or has not
    /// loaded: its cover alone (`chat_cover`).
    pub(crate) fn chat_page_body(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.chat_page_on() || !self.drawer.page.borrow().ready {
            return None;
        }
        let page = self.web.chat_body(ChatHost::Talk, true)?;
        // Not painted yet: laid out in its place under its cover.
        let shown = self.chat_page_shown();
        if !shown && !self.chat_page_placed(subject) {
            return None;
        }
        self.chat_page_echo();
        let rects = if shown { self.drawer.page.borrow().rects.clone() } else { Vec::new() };
        let footed = shown && self.chat_page_placed(subject);
        let rect = |name: &str| rects.iter().find(|(id, _)| id == name).map(|(_, at)| *at);
        let (field, caret, composer) = (rect("talk:field"), rect("talk:caret"), rect("talk:composer"));
        // Under its cover it takes no pointer: a press there is the drawer's.
        let body = div().id("chat-page");
        let body = match shown {
            true => self.page_pointer(body, ChatHost::Talk, cx),
            false => body.relative().flex_1().min_h_0().min_w_0(),
        };
        let body = body
            .child(page)
            .child(self.controls.marks(rects.iter().filter(|(id, _)| !PARTS.contains(&id.as_str())).cloned().collect()))
            .children(self.head_strip(ChatHost::Talk, subject, cx))
            .when(shown && crate::chat_trace::on(), |body| {
                // The frame that shows the page's newest paint (`chat_trace`).
                let seq = self.web.chat_seq(ChatHost::Talk);
                let paint = move |_, _, _: &mut Window, _: &mut gpui::App| {
                    crate::chat_trace::mark("chat_gpaint", || json!({ "seq": seq }))
                };
                body.child(canvas(|_, _, _| {}, paint).absolute().size_0())
            });
        // The page draws the field; the keys and the input method stay the window's (`chat_key`),
        // so the input method asks here, at the field the page drew, its caret where it drew it.
        let input = self.page_input("talk", field, caret, false, cx);
        if !footed {
            // Not painted yet, under its ground (`Sent::cover`): it takes the keys meanwhile.
            return Some(body.when(!shown, |body| body.child(input)).into_any_element());
        }
        let at = |[x, y, w, h]: [f32; 4]| div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
        // Dictation over the page: the ring round the field, the strip
        // floating above the composer.
        let ring = field.zip(self.dictate_ring(crate::dictate::Spot::Reply)).map(|(r, ring)| at(r).child(ring));
        let strip = composer.zip(self.dictate_strip(crate::dictate::Spot::Reply, true, cx)).map(|(r, strip)| {
            // At the composer's right, as wide as its controls: the words are in the field.
            let w = r[2].min(340.);
            let float = at([r[0] + r[2] - w, r[1] - 40., w, 36.]).flex().rounded_md().occlude();
            float.bg(rgb(theme::RAISED)).border_1().border_color(rgb(theme::BORDER_STRONG)).child(strip)
        });
        // Files from Finder, while the message can be written: their paths into it, quoted.
        let body = body.when(self.model.shown_draft_chat().is_some(), |body| {
            body.on_drop(cx.listener(|this, dropped: &gpui::ExternalPaths, window, cx| {
                let (paths, unreadable) = crate::dropped_names(dropped.paths());
                drop(this.dispatch(Action::TalkDrop { paths, unreadable }, this.input, window, cx));
            }))
        });
        Some(body.child(input).children(ring).children(strip).into_any_element())
    }

    /// A page's cover begins: drawn again as it says it is loading, and as it counts as stopped.
    fn cover_waits(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            for wait in [COVER_WAIT, SILENT_WAIT - COVER_WAIT] {
                cx.background_executor().timer(wait).await;
                drop(this.update(cx, |_, cx| cx.notify()));
            }
        })
        .detach();
    }

    /// Over `subject`'s page until it painted the conversation at its size: the ground, then
    /// (`COVER_WAIT`) its header, whose Terminal is the way out, and that it is loading. Never a
    /// stretched frame.
    pub(crate) fn chat_cover(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let shown = self.chat_page_shown();
        let (loading, begins) = self.drawer.page.borrow_mut().cover(&crate::talk::key(subject), shown);
        if begins {
            self.cover_waits(cx);
        }
        let ground = (!shown).then(|| div().absolute().inset_0().bg(rgb(theme::BACKGROUND)))?;
        if !loading {
            return Some(ground);
        }
        let header = self.chat_page_heads(subject).then(|| self.talk_header(subject, cx)).flatten();
        let line = div().p_4().text_sm().text_color(rgb(theme::MUTED)).child("Loading the conversation…");
        Some(ground.flex().flex_col().children(header).child(line))
    }

    /// Over a page that draws field `of` (at `field`, its caret at `caret`, in the page's points):
    /// the input method asks the window there, the keys staying the window's. `panel`: the page's
    /// bounds are the new-task box's content (an ⌥-click over it references nothing).
    pub(crate) fn page_input(
        &self,
        of: &'static str,
        field: Option<[f32; 4]>,
        caret: Option<[f32; 4]>,
        panel: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Canvas<()> {
        let active = self.model.field().is_some_and(|(has, _)| has == of);
        let (focus, entity, drawn) = (self.focus.clone(), cx.entity(), self.field.clone());
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let at = |[x, y, w, h]: [f32; 4]| {
                    gpui::Bounds::new(bounds.origin + gpui::point(px(x), px(y)), gpui::size(px(w), px(h)))
                };
                // Before the page reported its field (the first frames), the page's bounds: no key lost.
                let field = field.map(at);
                if let Some(field) = field {
                    drawn.borrow_mut().set_page(field, caret.map(at));
                } else if active {
                    // The input method's candidates by where the composer will be, not the screen's corner.
                    let caret = bounds.bottom_left() + gpui::point(px(16.), px(-48.));
                    drawn.borrow_mut().set_page(bounds, Some(gpui::Bounds::new(caret, gpui::size(px(1.), px(18.)))));
                }
                if panel {
                    drawn.borrow_mut().set_panel(bounds);
                    crate::field::listen_pointing(&entity, window);
                }
                if active {
                    window.handle_input(&focus, gpui::ElementInputHandler::new(field.unwrap_or(bounds), entity), cx);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// `body`, the place of the page at `host`, handing it the pointer (only the user's hand, the
    /// left button; the right one asks for a link's menu, the app's: never Chromium's) and taking its cursor.
    fn page_pointer(&self, body: Stateful<gpui::Div>, host: ChatHost, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let send = move |this: &mut Self, at, pointer, modifiers| {
            if this.input == Origin::User && this.model.annotated().is_none() {
                this.web.chat_pointer(host, at, pointer, modifiers)
            }
        };
        // As a web pane's (`web_body`): no page cursor while a click captures.
        let cursor = if self.model.annotated().is_none() { self.web.chat_cursor(host) } else { CursorStyle::Arrow };
        let release = move |this: &mut Self, e: &gpui::MouseUpEvent| {
            crate::chat_trace::mark("up", || json!({}));
            send(this, e.position, Pointer::Release { button: e.button, clicks: e.click_count }, e.modifiers)
        };
        let left = MouseButton::Left;
        // The card this frame draws: a press answers what the user saw, not one Chromium painted since.
        let shown = self.page_shown(host);
        let card = self.sent_at(host).filter(|_| shown).and_then(|sent| sent.drawn_card().cloned());
        body.relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .cursor(cursor)
            .on_mouse_down(
                left,
                cx.listener(move |this, e: &MouseDownEvent, _, _| {
                    // Before the press focuses its pane, which swaps the page.
                    if let Some(mut sent) = this.sent_at(host).filter(|_| this.input == Origin::User) {
                        sent.pressed_card = card.clone();
                    }
                    send(this, e.position, Pointer::Press { button: e.button, clicks: e.click_count }, e.modifiers)
                }),
            )
            .on_mouse_up(left, cx.listener(move |this, e, _, _| release(this, e)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, _| {
                    if this.input != Origin::User || this.model.annotated().is_some() {
                        return;
                    }
                    if let Some(mut sent) = this.sent_at(host) {
                        sent.menu_at = Some(e.position);
                    }
                    this.web.chat_menu(host, e.position);
                }),
            )
            // Let go outside it: a selection the page started still ends.
            .on_mouse_up_out(left, cx.listener(move |this, e, _, _| release(this, e)))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, _| {
                send(this, e.position, Pointer::Move(e.pressed_button), e.modifiers)
            }))
            .on_scroll_wheel(cx.listener(move |this, e: &ScrollWheelEvent, _, _| {
                let delta = e.delta.pixel_delta(px(16.));
                send(this, e.position, Pointer::Wheel { x: f32::from(delta.x), y: f32::from(delta.y) }, e.modifiers)
            }))
            .on_hover(cx.listener(move |this, hovered: &bool, window, _| {
                if !hovered {
                    send(this, window.mouse_position(), Pointer::Leave, Modifiers::default())
                }
            }))
    }

    /// A kept conversation pane's page (`chat_kept_sync`): its transcript and header, to read; a
    /// press focuses the pane, making it the shown conversation. Until it painted, the pane's ground;
    /// None for a pane with no page.
    pub(crate) fn chat_page_kept_body(
        &self,
        pane: PaneId,
        subject: &Subject,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let host = ChatHost::Pane(pane);
        // Its ground: under 1, the city behind its tab shows through (`city_behind`).
        let ground = div().size_full().when(self.model.pane_opacity(pane) == 1., |d| d.bg(rgb(theme::BACKGROUND)));
        // Loading: the pane's ground.
        let ready = self.sent_at(host)?.ready;
        let shown = self.page_shown(host);
        // Waited for once there is something to draw: a session's file may not be read, or written, yet.
        if self.page_transcript(subject).is_none() {
            self.sent_at(host)?.uncovered();
        } else if self.sent_at(host)?.cover(&crate::talk::key(subject), shown).1 {
            self.cover_waits(cx);
        }
        // Its renderer ended, or it never draws: says why, never a blank pane.
        if let Some(stop) = self.kept_page_stop(pane) {
            return Some(self.page_stop_body(Some(pane), Some(subject), stop, cx));
        }
        let Some(page) = self.web.chat_body(host, true).filter(|_| ready) else {
            return Some(ground.into_any_element());
        };
        // Until it painted: the pane's press (`click_pane`) still lands, the stale page gets none.
        let cover = (!shown).then(|| {
            div().absolute().inset_0().occlude().bg(rgb(theme::BACKGROUND)).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| this.click_pane(pane, e, window, cx)),
            )
        });
        let body = self.page_pointer(div().id(("chat-kept", pane as usize)), host, cx);
        let body = body.child(page).children(self.head_strip(host, subject, cx)).children(cover);
        Some(ground.flex().flex_col().child(body).into_any_element())
    }

    /// A key's echo, the page's: drawn once the page drew the push that carried it and Chromium
    /// painted a frame since the push (that frame's: a still page paints only on a change). This
    /// frame shows it.
    fn chat_page_echo(&self) {
        let painted = self.web.chat_painted(ChatHost::Talk);
        let mut sent = self.drawer.page.borrow_mut();
        let (Some(at), Some(pushed), Some(_)) = (sent.keyed, sent.pushed, sent.drew) else { return };
        if painted.is_some_and(|painted| painted >= pushed) {
            sent.echoes.push(at.elapsed().as_secs_f32() * 1000.);
            (sent.keyed, sent.echo, sent.pushed, sent.drew) = (None, None, None, None);
        }
    }

    /// The page's transcript has text selected: ⌘C has something to copy.
    pub(crate) fn chat_page_selected(&self) -> bool {
        self.drawer.page.borrow().selection && self.chat_page_keyed()
    }

    /// The drawer has the keyboard (its field, or the drawer itself): ⌘C is its, not a terminal's
    /// the user moved to since selecting in the page.
    fn chat_page_keyed(&self) -> bool {
        use ottospace_core::model::Mode;
        let writable = self.model.shown_draft_chat().is_some();
        matches!((self.model.mode(), writable), (Mode::Talk, _) | (Mode::Normal, false))
            && self.chat_page_subject().is_some()
            && self.web.chat_open(ChatHost::Talk)
    }

    /// ⌘A after the user's press in the page's transcript: all of it. False: another's.
    pub(crate) fn chat_page_select_all(&self) -> bool {
        let on = self.input == Origin::User && self.chat_page_pressed() && self.chat_page_keyed();
        if on {
            self.web.chat_run(ChatHost::Talk, "window.chatSelectAll()");
        }
        on
    }

    /// The user's last press was in the page's transcript, and nothing typed or pasted since.
    pub(crate) fn chat_page_pressed(&self) -> bool {
        self.drawer.page.borrow().pressed
    }

    /// A press anywhere, before the page says it was in its transcript, or an edit: ⌘A and ⌘C are the field's.
    pub(crate) fn chat_page_unpress(&self) {
        self.drawer.page.borrow_mut().pressed = false;
        self.drawer.kept.borrow_mut().values_mut().for_each(|sent| sent.pressed = false);
    }

    /// The user's `key`: Esc with the page's transcript selected clears that alone (true: taken); typing
    /// gives ⌘A back. With the keyboard elsewhere (a watched session), only right after a press there.
    pub(crate) fn chat_page_key(&self, key: &str, mods: ottospace_core::keys::Mods) -> bool {
        if self.input != Origin::User {
            return false;
        }
        let ours = self.model.mode() == ottospace_core::model::Mode::Talk || self.chat_page_pressed();
        if ottospace_core::terminal::clears_selection(key, mods, ours && self.chat_page_selected()) {
            self.drawer.page.borrow_mut().selection = false;
            self.web.chat_run(ChatHost::Talk, "window.chatDeselect()");
            return true;
        }
        if !mods.cmd {
            self.chat_page_unpress();
        }
        false
    }

    /// ⌘C with the page's transcript selected: the page is asked for its words (`Ask::Copied`).
    /// False: the page has none selected.
    pub(crate) fn chat_page_copy(&self) -> bool {
        let mut sent = self.drawer.page.borrow_mut();
        if !sent.selection || !self.chat_page_keyed() || self.input != Origin::User {
            return false;
        }
        sent.serial += 1;
        let serial = sent.serial;
        (sent.copy, sent.copying) = (Some(serial), Vec::new());
        drop(sent);
        self.web.chat_run(ChatHost::Talk, &format!("window.chatCopy({serial})"));
        true
    }

    /// What the page said since the last look, each read against what it shows (`chat_page::ask`)
    /// and carried out as the user's: only the user's hand reaches it.
    pub(crate) fn chat_page_heard(&mut self, window: &Window, cx: &mut Context<Self>) {
        // A press that focused a kept pane: its page is the shown one's before its click is heard,
        // so the click acts (Allow, Send now, Done) at once.
        self.chat_talk_follows();
        let heard = self.web.chat_take(ChatHost::Talk);
        if heard.is_empty() {
            return self.chat_kept_heard(window, cx);
        }
        crate::chat_trace::mark("heard", || json!({ "n": heard.len() }));
        // Its messages are about the conversation it holds, open or warm; clicks come only on show.
        let subject = self.chat_page_held();
        let key = subject.as_ref().map(crate::talk::key).unwrap_or_default();
        for (message, at) in heard {
            // Loaded (again), the drawer open or not: everything is sent anew.
            if chat_page::ask(&message, &View::default(), "") == Ok(Ask::Ready) {
                self.drawer.page.borrow_mut().loaded();
                let shown = self.chat_page_subject().is_some();
                self.web.chat_run(ChatHost::Talk, &format!("window.__shown = {shown}"));
                self.theme_page(ChatHost::Talk);
                // Measuring: the page traces too, and pings bound its clock's offset from the app's.
                if crate::chat_trace::on() {
                    self.web.chat_run(ChatHost::Talk, "window.__trace = true");
                    for _ in 0..20 {
                        let ping = format!("window.__ping({})", crate::chat_trace::now_us());
                        self.web.chat_run(ChatHost::Talk, &ping);
                    }
                }
                continue;
            }
            let Some(subject) = subject.clone() else { continue };
            // Read against the model as it is now: a click queued across a file read anew names an
            // entry since replaced, whose revision is newer than the one drawn (`ask` refuses it).
            self.chat_page_push(ChatHost::Talk, &subject);
            let sent = self.drawer.page.borrow();
            let empty = View::default();
            let asked = chat_page::ask(&message, sent.view.as_ref().unwrap_or(&empty), &key);
            drop(sent);
            // A header press from when it was kept: Done, read against the header it was on.
            let head_press = serde_json::from_str::<Value>(&message).is_ok_and(|m| m["t"] == "head");
            let was_kept = head_press.then(|| self.drawer.page.borrow_mut().kept_head.take()).flatten();
            // Done still on offer (not while its agent stops).
            let done = self.model.finish(&self.model.hosted(&subject)).is_some_and(|buttons| buttons.done);
            let asked = match (asked, was_kept.filter(|_| done)) {
                (Err(_), Some(head)) => {
                    let view = View { head: Some(head), ..View::default() };
                    chat_page::ask(&message, &view, &key).and_then(|ask| match ask {
                        Ask::Head(id) if id == "talk-done" => Ok(Ask::Head(id)),
                        _ => Err("not Done".into()),
                    })
                }
                (asked, _) => asked,
            };
            let sent = self.drawer.page.borrow();
            // A place in the draft measured on an older one (a key came between): dropped.
            let stale = matches!(asked, Ok(Ask::Press { .. } | Ask::Drag(_) | Ask::Caret { .. }))
                && serde_json::from_str::<Value>(&message)
                    .ok()
                    .and_then(|m| m["seen"].as_u64())
                    .is_none_or(|seen| seen < sent.draft_at);
            drop(sent);
            if stale {
                continue;
            }
            // The user's acts only while the drawer shows it: one queued as it closed does nothing.
            let told = asked.as_ref().is_ok_and(|ask| ask.reach() == Reach::Told);
            // When Chromium said it: a paint after that shows what it drew.
            self.drawer.page.borrow_mut().said = Some(at);
            match asked {
                Ok(_) if !told && self.chat_page_subject().as_ref() != Some(&subject) => {}
                Ok(ask) => self
                    .with_origin(Origin::User, |this| this.chat_page_asked(ChatHost::Talk, &subject, ask, window, cx)),
                Err(why) => log::warn!("the conversation page asked what it may not: {why}"),
            }
            self.chat_page_clicked(ChatHost::Talk, &message);
        }
        // What it asked shown at once, on a frame of its own: not at the app's next frame. Off show
        // nothing of it is drawn.
        self.chat_page_sync();
        self.web.chat_frame(ChatHost::Talk);
        if self.chat_page_subject().is_some() {
            cx.notify();
        }
        // After the shown one's: a key's echo first.
        self.chat_kept_heard(window, cx);
    }

    /// What each kept pane's page said: its loading, where it drew, and what only changes how it reads
    /// (a group opened, a link or picture followed). Its pane's press makes it the shown
    /// conversation's page, which hears the rest.
    fn chat_kept_heard(&mut self, window: &Window, cx: &mut Context<Self>) {
        for (pane, subject) in self.chat_pages_kept() {
            let host = ChatHost::Pane(pane);
            let heard = self.web.chat_take(host);
            if heard.is_empty() {
                continue;
            }
            let key = crate::talk::key(&subject);
            for (message, at) in heard {
                if chat_page::ask(&message, &View::default(), "") == Ok(Ask::Ready) {
                    if let Some(mut sent) = self.sent_at(host) {
                        sent.loaded();
                    }
                    self.web.chat_run(host, "window.__shown = true");
                    self.theme_page(host);
                    continue;
                }
                self.chat_page_push(host, &subject);
                let Some(mut sent) = self.sent_at(host) else { continue };
                let empty = View::default();
                let asked = chat_page::ask(&message, sent.view.as_ref().unwrap_or(&empty), &key);
                sent.said = Some(at);
                drop(sent);
                // Not the user's acts (`Reach::Act`): those wait for its pane to be focused.
                let reads = asked.as_ref().is_ok_and(|ask| ask.reach() != Reach::Act);
                match asked {
                    Ok(ask) if reads => {
                        self.with_origin(Origin::User, |this| this.chat_page_asked(host, &subject, ask, window, cx))
                    }
                    Ok(_) => {}
                    Err(why) => log::warn!("a conversation pane's page asked what it may not: {why}"),
                }
                self.chat_page_clicked(host, &message);
            }
            self.chat_page_push(host, &subject);
            self.web.chat_frame(host);
            cx.notify();
        }
    }

    /// A group's click: the page drew it opened or closed at once, so its row is sent again (as the
    /// core has it, refused or not) and the page told it was read (`clicks`).
    fn chat_page_clicked(&self, host: ChatHost, message: &str) {
        let Ok(value) = serde_json::from_str::<Value>(message) else { return };
        let (Some("group"), Some(id), Some(n)) = (value["t"].as_str(), value["id"].as_u64(), value["n"].as_u64())
        else {
            return;
        };
        let Some(mut sent) = self.sent_at(host) else { return };
        sent.rows.remove(&id);
        (sent.signature, sent.rows_signature, sent.clicks) = (None, None, sent.clicks.max(n));
    }

    /// A press or drag in the page's field: the keyboard to it first, as a press in the native one.
    fn chat_page_edit(&mut self, edit: Edit, window: &Window, cx: &mut Context<Self>) {
        if self.model.field().is_none_or(|(of, _)| of != "talk") {
            self.dispatch(Action::TalkKeys { on: true }, Origin::User, window, cx);
        }
        self.dispatch(Action::FieldEdit { edit }, Origin::User, window, cx);
    }

    /// The page at `host` drew push `serial`: a paint after this shows it.
    fn page_drew(&self, host: ChatHost, serial: u64) {
        let Some(mut sent) = self.sent_at(host) else { return };
        sent.drawn = sent.drawn.max(serial);
        // It drew as the shown one's: a press after this was on that header.
        if serial >= sent.began {
            sent.kept_head = None;
        }
        let said = sent.said.unwrap_or_else(std::time::Instant::now);
        sent.heard = Some((sent.drawn, said));
        // Or a later push's, drawn in one frame with it.
        if sent.echo.is_some_and(|echo| serial >= echo) {
            sent.drew = Some(std::time::Instant::now());
        }
        // Under its cover still: its paint may have come before this, and an idle
        // page paints no other. One more, so it shows.
        // So with a card: its keys wait for the paint that shows it.
        let waits = |from: u64| serial >= from && sent.painted < from;
        let covered = waits(sent.began) || (sent.carded.1.is_some() && waits(sent.carded.0));
        drop(sent);
        if covered {
            self.web.chat_repaint(host);
        }
    }

    /// One ask of the page's, as the native control's click or key does it.
    fn chat_page_asked(
        &mut self,
        host: ChatHost,
        subject: &Subject,
        ask: Ask,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // Its composer, card and what docks on them: whom it writes to (a call's member that asks). A city's
        // card is its own task's, whoever the conversation writes to.
        let to = match host {
            ChatHost::City => subject.clone(),
            _ => self.model.addressed(&self.model.hosted(subject)),
        };
        let task = to.task();
        let byte = |this: &Self, at: usize| this.model.chat(&to).map_or(0, |chat| chat.draft.byte(at));
        match ask {
            Ask::Ready => {}
            Ask::Group(id) if let Some(run) = run_of(id) => {
                if let Some(task) = task {
                    self.dispatch(Action::RunFold { task, run }, Origin::User, window, cx);
                }
            }
            Ask::Group(id) => {
                self.toggle_group(subject, id, cx);
                crate::chat_trace::mark("toggled", || json!({}));
            }
            // A piece on the question card, beside.
            Ask::Proof(n) => {
                if let Some(task) = task {
                    self.dispatch(Action::EvidenceOpen { task, n }, self.input, window, cx);
                }
            }
            // A proof row's click opens its piece beside.
            Ask::Row(id) => match self.proof_row(subject, id) {
                Some(row) => {
                    self.dispatch(Action::EvidenceOpen { task: row.task, n: row.n }, self.input, window, cx);
                }
                None if self.call_go(subject, id, window, cx) => {}
                None => self.toggle_row(subject, id, cx),
            },
            Ask::Link { id, n, rev, cmd, menu } => {
                let Some(mut sent) = self.sent_at(host) else { return };
                let drawn = sent.links.iter().rev().find(|(at, _)| *at == rev).map(|(_, links)| links);
                let target = drawn.and_then(|links| links.get(&id)).and_then(|links| links.get(n).cloned());
                let at = if menu { sent.menu_at.take() } else { None };
                drop(sent);
                match (target, at) {
                    (Some(target), Some(at)) => self.open_row_menu_at(MenuOf::Link(target, None), at, window, cx),
                    (Some(target), None) if !menu => {
                        self.open_link(&Links::Chat(subject.clone()), &target, cmd, window, cx)
                    }
                    _ => {}
                }
            }
            Ask::QuestionLink { card, tab, n, cmd, menu } => {
                let at = self.sent_at(host).filter(|_| menu).and_then(|mut sent| sent.menu_at.take());
                let target = self.asked(&card, tab).and_then(|(_, links)| links.into_iter().nth(n));
                match (target, at) {
                    (Some(target), Some(at)) => self.open_row_menu_at(MenuOf::Link(target, None), at, window, cx),
                    (Some(target), None) if !menu => {
                        self.open_link(&Links::Chat(card.of.clone()), &target, cmd, window, cx)
                    }
                    _ => {}
                }
            }
            Ask::CallFile(id) => self.open_call_file(subject, id, window, cx),
            Ask::Step(id) => self.steps_show(subject, id, window, cx),
            Ask::Pressed(on) => {
                if let Some(mut sent) = self.sent_at(host) {
                    sent.pressed = on;
                }
            }
            Ask::Controls(rects) => {
                if let Some(mut sent) = self.sent_at(host) {
                    sent.rects = rects;
                }
            }
            Ask::Press { at, count, shift } => {
                self.chat_page_edit(Edit::Click { at: byte(self, at), count, shift }, window, cx)
            }
            Ask::Drag(to) => self.chat_page_edit(Edit::Drag { to: byte(self, to) }, window, cx),
            // The shown page's field alone: a kept page's draft is not the one typed in.
            Ask::Caret { up, down, .. } if host == ChatHost::Talk => self.field.borrow_mut().set_page_moves(up, down),
            Ask::Caret { .. } => {}
            Ask::Queue { id, edit: true } => drop(self.dispatch(Action::QueueEdit { id }, Origin::User, window, cx)),
            Ask::Queue { id, edit: false } => drop(self.dispatch(Action::QueueRemove { id }, Origin::User, window, cx)),
            Ask::QueueNow => drop(self.dispatch(Action::QueueSendAll, Origin::User, window, cx)),
            Ask::Brief(does) => {
                if let Some(id) = task {
                    self.dispatch(Action::Brief { id, does }, Origin::User, window, cx);
                }
            }
            Ask::Handoff => {
                if let Some(id) = task {
                    self.dispatch(Action::HandoffFold { id }, Origin::User, window, cx);
                }
            }
            Ask::HandoffContinue => {
                if let Some(id) = task {
                    self.dispatch(Action::HandoffContinue { id, agent: None }, Origin::User, window, cx);
                }
            }
            Ask::Mic => self.dictate_toggle(window, cx),
            Ask::Comment => self.error = self.comment_start(Origin::User, true, window, cx).err(),
            Ask::Model => self.open_row_menu(MenuOf::Model(subject.clone()), false, window, cx),
            Ask::Effort => self.open_row_menu(MenuOf::Effort(subject.clone()), false, window, cx),
            Ask::StartPick(pick) => {
                if let Some(id) = task {
                    self.open_row_menu(MenuOf::Start(id, pick), false, window, cx);
                }
            }
            Ask::Mode => self.open_row_menu(MenuOf::Permission(subject.clone()), false, window, cx),
            Ask::Start => drop(self.dispatch(Action::TalkStart, Origin::User, window, cx)),
            Ask::Offer("offer-restart") => drop(self.dispatch(Action::TalkRestart, Origin::User, window, cx)),
            Ask::Offer("offer-resume") => {
                drop(self.dispatch(Action::TalkResume { on: true }, Origin::User, window, cx))
            }
            Ask::Offer("offer-resume-cancel") => {
                drop(self.dispatch(Action::TalkResume { on: false }, Origin::User, window, cx))
            }
            Ask::Offer("offer-wake") => drop(self.dispatch(Action::TalkWake, Origin::User, window, cx)),
            Ask::Offer(_) => {}
            Ask::Keys => drop(self.dispatch(Action::TalkKeys { on: true }, Origin::User, window, cx)),
            Ask::ImageRemove(id) => drop(self.dispatch(Action::ImageRemove { id }, Origin::User, window, cx)),
            Ask::Picture { id, n, cmd } => {
                // A message's image, as a native click on it.
                if let Some(images) = self.message_images_of(subject, id) {
                    return self.open_message_image(&images, n, window, cx);
                }
                self.reply_picture(subject, id, n, cmd, window, cx);
            }
            Ask::DiffPath { id, file, cmd } => {
                let repo = self.repo_of(subject);
                let diff = self
                    .page_transcript(subject)
                    .and_then(|(t, _)| t.items().find(|item| item.id == id))
                    .and_then(|item| match &item.entry {
                        ottospace_core::transcript::Entry::Tool { diff: Some(diff), .. } => Some(diff.clone()),
                        _ => None,
                    });
                let target = diff.and_then(|diff| diff.files.get(file)?.target(repo.as_deref()));
                if let Some(target) = target {
                    self.open_link(&Links::Chat(subject.clone()), &target, cmd, window, cx);
                }
            }
            // What the native Copy copies: the message as written or plain, a code block, a call's part as drawn.
            Ask::Copy { id, of, rev } => {
                use ottospace_core::{chat_page::settled, transcript::Entry};
                // The entry as the page drew it: one changed since (a reply streamed on) copies nothing.
                let entry = self.page_transcript(subject).and_then(|(t, _)| t.items().find(|item| item.id == id));
                let Some(entry) = entry.filter(|item| item.rev <= rev) else { return };
                // Parsed from its own text: a kept page's rows are its file's, not the chat's parse cache.
                let text = match (of, &entry.entry) {
                    (CopyOf::Plain | CopyOf::Markdown, Entry::User { text, .. }) => Some(text.text().to_string()),
                    (CopyOf::Markdown, Entry::Assistant { text, streaming }) => {
                        Some(settled(text.text(), *streaming).to_string())
                    }
                    (CopyOf::Plain, Entry::Assistant { text, streaming }) => {
                        Some(crate::markdown::plain(&crate::markdown::parse(settled(text.text(), *streaming), None)))
                    }
                    (CopyOf::Code(n), Entry::Assistant { text, streaming }) => {
                        let mut all = Vec::new();
                        let blocks = crate::markdown::parse(settled(text.text(), *streaming), None);
                        crate::conversation::codes(&blocks, &mut |code| all.push(code.to_string()));
                        all.into_iter().nth(n)
                    }
                    // As drawn; the input cleaned.
                    (CopyOf::Input | CopyOf::Output, _) => self.sent_at(host).and_then(|sent| {
                        let call = chat_page::shown_call(sent.view.as_ref()?, id)?;
                        match of {
                            CopyOf::Input => call.input.as_deref().map(ottospace_core::transcript::clean),
                            _ => call.output.clone(),
                        }
                    }),
                    _ => None,
                };
                if let Some(text) = text {
                    self.copy_untrusted(text, cx);
                }
            }
            Ask::Selection(has) => {
                if let Some(mut sent) = self.sent_at(host) {
                    sent.selection = has;
                }
            }
            Ask::Copied { serial, part, of, text } => {
                let Some(mut sent) = self.sent_at(host) else { return };
                if sent.copy != Some(serial) {
                    return;
                }
                // Too much to copy, a part out of order or a count changed (none should be): said,
                // never a silent miss.
                if of == 0 || part != sent.copying.len() || (part > 0 && of != sent.copy_of) {
                    (sent.copy, sent.copying) = (None, Vec::new());
                    drop(sent);
                    let why = if of == 0 {
                        "Too much selected to copy: select less"
                    } else {
                        "The copy did not arrive whole"
                    };
                    self.error = Some(why.into());
                    return cx.notify();
                }
                sent.copying.push(text);
                sent.copy_of = of;
                // The next part, asked once this one came: never more than one on the bridge.
                if sent.copying.len() < of {
                    let next = sent.copying.len();
                    drop(sent);
                    self.web.chat_run(host, &format!("window.chatCopyPart({serial}, {next})"));
                    return;
                }
                let whole = std::mem::take(&mut sent.copying).concat();
                sent.copy = None;
                drop(sent);
                if !whole.is_empty() {
                    self.copy_untrusted(whole, cx);
                }
            }
            Ask::Drew(serial) => self.page_drew(host, serial),
            Ask::Frames { n, p50, p95, max } => {
                if let Some(mut sent) = self.sent_at(host) {
                    sent.frames = Some((n, p50, p95, max));
                }
            }
            Ask::Moving(on) => self.web.chat_moving(host, on),
            Ask::Frame => {}
            // A card's button as its key: the core refuses it if another card is first by then.
            // Nor unless the press went down on a frame that drew it.
            Ask::Card { card, .. } | Ask::Question { card, .. } if !self.card_pressed(&card) => {}
            Ask::Card { card, act } => {
                if act == CardAct::Note {
                    // Its words are typed: the keyboard to the drawer first.
                    self.dispatch(Action::TalkKeys { on: true }, Origin::User, window, cx);
                }
                drop(self.dispatch(card_action(card, act), Origin::User, window, cx));
            }
            // A question card's control as its key: the core refuses it if another card is first.
            Ask::Question { card, act } => {
                // Its "Other…" words are typed: the keyboard to the drawer first.
                self.dispatch(Action::TalkKeys { on: true }, Origin::User, window, cx);
                drop(self.dispatch(Action::TalkAsk { card, act }, Origin::User, window, cx));
            }
            // The model menu's row, as the native menu's click.
            Ask::Menu(n) => self.row_menu_choose(Some(n), window, cx),
            Ask::Mention(index) => {
                let act = ottospace_core::model::mention::Mention::Take { index };
                drop(self.dispatch(Action::TalkMention { act }, Origin::User, window, cx));
            }
            // The new-task box's (`task_box`): a conversation's view has none.
            Ask::Open
            | Ask::More(_)
            | Ask::Over(_)
            | Ask::Sheet
            | Ask::Tag(_)
            | Ask::Switch
            | Ask::There
            | Ask::Now
            | Ask::Chip(_) => {}
            Ask::Pr { browser } => {
                if let Some(path) = self.chat_checkout(&self.model.hosted(subject)) {
                    self.dispatch(Action::PrOpen { path, browser }, Origin::User, window, cx);
                }
            }
            // Ask's card's alone (`ask_slip`): a conversation's page draws none.
            Ask::Slip { .. } => {}
            Ask::RowAsk { id, act } => {
                self.dispatch(act.action(id), self.input, window, cx);
            }
            Ask::Dispatch { act, .. } => {
                let held = self.sent_at(host).and_then(|sent| chat_page::held(sent.view.as_ref()?));
                if let Some(held) = held {
                    let action = Action::AskTaskAnswer { task: held.task, send: act == DispatchAct::Send };
                    self.dispatch(action, Origin::User, window, cx);
                }
            }
            Ask::Head(id) => match id.as_str() {
                "talk-wide" => self.drawer_pull(window, cx),
                "talk-close" => self.drawer_toggle(window, cx),
                name => {
                    // A face, `+n` or a list row: the keyboard to the drawer first (Esc goes back), as natively.
                    if name == "faces-more" || name.starts_with("face:") || name.starts_with("switch:") {
                        self.dispatch(Action::TalkKeys { on: true }, Origin::User, window, cx);
                    }
                    drop(self.activate_drawer("talk", name, window, cx))
                }
            },
        }
    }
}

/// The page's state for the socket: never a word, only that it is on and what it drew; in a test
/// run, its keys' echo times and its last scroll's frame times.
pub(crate) fn snapshot(on: bool, sent: &Sent, origin: [f32; 2]) -> Value {
    let rows = sent.view.as_ref().map(|view| {
        let count = |kind: fn(&Row) -> bool| view.rows.iter().filter(|row| kind(row)).count();
        json!({
            "groups": count(|row| matches!(row, Row::Group { .. })),
            "open": count(|row| matches!(row, Row::Group { open: true, .. })),
            "calls": count(|row| matches!(row, Row::Call(_))),
            "says": count(|row| matches!(row, Row::Say { .. })),
            // Notes (a subtask's, the CLI's), and notices on a rule (an agent stopped, resumed) or not.
            "notes": count(|row| matches!(row, Row::Note { .. })),
            // What the runner did, a row a turn; and those open.
            "activity": count(|row| matches!(row, Row::Activity { .. })),
            "activity_open": count(|row| matches!(row, Row::Activity { open: true, .. })),
            // Runs of the task's uses of an app pane.
            "uses": count(|row| matches!(row, Row::Uses { .. })),
            "dividers": count(|row| matches!(row, Row::Notice { notice, .. } if divider(notice).is_some())),
            "resumed": count(|row| matches!(row, Row::Notice { notice: ottospace_core::transcript::Notice::Resumed { .. }, .. })),
            "working": view.working.as_ref().is_some_and(|working| !working.waits && working.wakes.is_none()),
            // Its turn over, a background task runs; never the task's words.
            "waiting": view.working.as_ref().is_some_and(|working| working.waits),
            // Its last call's board: open, its posts numbered and not; never a word.
            "board": view.rows.iter().rev().find_map(|row| match row {
                Row::Board { id, open, board } if is_board(*id) => {
                    Some(json!({ "open": open, "posts": board.posts.iter().filter(|post| post.n.is_some()).count() }))
                }
                _ => None,
            }),
            // The tabs of a call whose agent needs you, a count.
            "asking": view.head.as_ref().map(|head| head.lanes.iter().filter(|lane| lane.state == chat_page::HeadState::Need).count()),
            // It sleeps until its own wake; never why.
            "asleep": view.working.as_ref().is_some_and(|working| working.wakes.is_some()),
            // The idle line saying how long ago the last message came; never when.
            "said": view.said.is_some(),
            // Answered cards' rows by verdict, a stale one apart; never what they asked.
            "allowed": count(|row| matches!(row, Row::Answer { verdict: chat_page::Verdict::Allowed, .. })),
            "denied": count(|row| matches!(row, Row::Answer { verdict: chat_page::Verdict::Denied, .. })),
            "answered": count(|row| matches!(row, Row::Answer { verdict: chat_page::Verdict::Answered, .. })),
            "declined": count(|row| matches!(row, Row::Answer { verdict: ottospace_core::chat_page::Verdict::Declined, .. })),
            "quoted": count(|row| matches!(row, Row::Answer { message: Some(_), .. })),
            // The user's last answer, if here: how bright its mark is (`level`) and its `count`.
            "win": view.rows.iter().find_map(|row| match row {
                Row::Answer { win: Some(win), .. } => Some(json!({ "level": win.level, "count": win.count })),
                _ => None,
            }),
            "withdrawn": count(|row| matches!(row, Row::Answer { verdict: chat_page::Verdict::Withdrawn, stale: false, .. })),
            "stale": count(|row| matches!(row, Row::Answer { stale: true, .. })),
        })
    });
    let foot = sent.view.as_ref().and_then(|view| view.foot.as_ref()).map(|foot| {
        json!({
            "draft": foot.draft.is_some(),
            // The input method's marked text, in UTF-16 units; never its words.
            "marked": foot.draft.as_ref().and_then(|draft| draft.marked).map(|[from, to]| to - from),
            "editing": foot.editing.is_some(),
            "queued": foot.queue.as_ref().map_or(0, |queue| queue.rows.len()),
            "send_now": foot.queue.as_ref().is_some_and(|queue| queue.now.is_some()),
            "brief": foot.brief.as_ref().map(|brief| json!({
                "state": brief.state, "open": brief.open, "needs": brief.needs,
                "shelf": brief.shelf.as_ref().map(crate::conversation::shelf_json),
            })),
            // Never its words: whose, how many it replaced, open.
            "handoff": foot.handoff.as_ref().map(|h| json!({ "runner": h.runner, "replaced": h.replaced, "open": h.open, "next": h.next })),
            "ghost": foot.ghost,
            "chips": foot.chips.len(),
            "mic": foot.mic,
            "comment": foot.comment,
            "comments": foot.comments.len(),
            "images": foot.images.len(),
            "thumbs": foot.images.iter().filter(|id| sent.thumbs.get(*id) == Some(&true)).count(),
        })
    });
    let test = std::env::var_os("OTTOSPACE_E2E").is_some();
    // The header: its state, the line's key (state and station), the lit dots, the hover's rows
    // and controls, where its parts are; never a word.
    // In the window's points, as other controls' (the page's top-left is its host's, `origin`).
    let rect = |name: &str| sent.rect(name).map(|[x, y, w, h]| json!([x + origin[0], y + origin[1], w, h]));
    let head = sent.view.as_ref().and_then(|view| view.head.as_ref()).map(|head| {
        let lit = |of: chat_page::DotLit| {
            head.readout.dots.iter().filter(|dot| dot.lit == of).map(|dot| dot.station).collect::<Vec<_>>()
        };
        let spent = head.readout.spent.as_ref().map(|w| {
            let rows: Vec<_> = w.rows.iter().map(|row| row.station).collect();
            json!({ "rows": rows, "calls": w.calls, "model": w.model })
        });
        let rects = test.then(|| {
            json!({
                "head": rect("talk:head"),
                "matrix": rect("talk:matrix"),
                "spent": rect("talk:spent"),
                "strip": rect("talk:strip"),
                "done": rect("talk:talk-done"),
            })
        });
        json!({
            "state": head.readout.state,
            "key": head.readout.status.key,
            "icon": head.readout.status.icon,
            "on": lit(chat_page::DotLit::On),
            "wait": lit(chat_page::DotLit::Wait),
            "used": lit(chat_page::DotLit::Used),
            "spent": spent,
            "context": head.readout.context.as_ref().map(|c| c.used),
            "controls": head.controls.iter().map(|c| c.id).collect::<Vec<_>>(),
            "drawer": head.drawer,
            // The faces drawn, how many more, the list open; never their words.
            "faces": head.faces.as_ref().map_or(0, |f| f.shown.len()),
            "faces_more": head.faces.as_ref().map_or(0, |f| f.more),
            "switcher": head.faces.as_ref().is_some_and(|f| f.list.is_some()),
            "number": if test { head.number.as_deref() } else { None },
            "rects": rects,
        })
    });
    // The permission card over the composer: its state, where it is; never its words.
    let card = sent.view.as_ref().and_then(|view| view.card.as_ref()).map(|card| {
        json!({
            // Whose it is.
            "task": card.by.task(),
            "ticket": card.ticket,
            "icon": card.icon,
            "allowable": card.allowable,
            "cut": card.cut.is_some(),
            "expanded": card.expanded,
            "diff": card.diff.is_some(),
            "claim": card.claim.is_some(),
            "why": card.why.is_some(),
            "more": card.more,
            "note": card.note.as_ref().map(|note| json!({ "chars": note.text.chars().count(), "keys": note.keys })),
            "rect": if test { rect("talk:chat-card") } else { None },
            "allow": if test { rect("talk:chat-allow") } else { None },
        })
    });
    // The question card over the composer: its shape, where it is; never its words.
    let ask = sent.view.as_ref().and_then(|view| view.ask.as_ref()).map(|ask| {
        let other = ask.rows.last().and_then(|row| row.other.as_ref());
        json!({
            "ticket": ask.ticket,
            "tabs": ask.tabs.len(),
            "answered": ask.answers,
            "tab": ask.tab,
            "review": ask.review,
            "multi": ask.multi,
            "rows": ask.rows.len(),
            "cursor": ask.cursor,
            "picked": ask.rows.iter().enumerate().filter(|(_, row)| row.picked).map(|(n, _)| n).collect::<Vec<_>>(),
            "rec": ask.rows.iter().position(|row| row.rec),
            "missing": ask.rows.iter().filter(|row| row.missing).count(),
            "other": other.map(|other| json!({ "chars": other.text.chars().count(), "keys": other.keys })),
            "submit": ask.submit,
            "more": ask.more,
            "rect": if test { rect("talk:chat-ask") } else { None },
            "context": if test { rect("talk:chat-ask-context") } else { None },
        })
    });
    // The model menu it draws: how many rows, which is on, picked for next, the keys' row; never a name.
    let menu = sent.view.as_ref().and_then(|view| view.menu.as_ref()).map(|menu| {
        json!({
            "rows": menu.rows.len(),
            "on": menu.rows.iter().position(|row| row.on),
            "next": menu.rows.iter().position(|row| row.next),
            "selected": menu.selected,
            "turn": menu.foot == "From the next turn",
        })
    });
    // A test's alone: the blocks of what sent the task its words, each: its row, how many rows are over it, open, held,
    // its steps and how many lines; never a word of them.
    let rows_drawn = sent.view.as_ref().map(|view| view.rows.as_slice()).unwrap_or_default();
    let dispatched = rows_drawn.iter().enumerate().filter_map(|(at, row)| match row {
        Row::Board { id, open, board } if !is_board(*id) => {
            let steps: Vec<Value> = board.steps.iter().map(|step| json!(step.state)).collect();
            let held = board.held.is_some();
            Some(json!({ "id": id, "at": at, "open": open, "held": held, "steps": steps, "lines": board.lines.len() }))
        }
        _ => None,
    });
    let dispatched: Vec<Value> = dispatched.collect();
    let frames = sent.frames.map(|(n, p50, p95, max)| json!({ "n": n, "p50": p50, "p95": p95, "max": max }));
    json!({
        "dispatched": test.then_some(dispatched),
        "on": on,
        "ready": sent.ready,
        // Its cover says it is loading.
        "loading": sent.loading(),
        "rows": rows,
        "foot": foot,
        "head": head,
        "card": card,
        "ask": ask,
        "menu": menu,
        "selection": sent.selection,
        "controls": sent.rects.len(),
        "echo": if test { spread(&sent.echoes) } else { Value::Null },
        "frames": if test { frames } else { None },
    })
}

#[cfg(test)]
mod tests {
    /// The wait for a page goes on as it loads and is pushed to; another conversation's, or one
    /// that counted as stopped, begins anew.
    #[test]
    fn a_pages_wait_goes_on_until_it_shows() {
        use super::{COVER_WAIT, SILENT_WAIT, Sent};
        let ago = |wait: std::time::Duration| std::time::Instant::now().checked_sub(wait).unwrap();
        let mut sent = Sent::default();
        assert_eq!(sent.cover("a", false), (false, true));
        assert_eq!(sent.cover("a", false), (false, false));
        sent.unshown = Some(("a".into(), ago(COVER_WAIT)));
        sent.loaded();
        sent.began = 3;
        assert_eq!(sent.cover("a", false), (true, false), "still loading once ready and pushed to");
        assert_eq!(sent.cover("b", false), (false, true), "another conversation's wait");
        sent.unshown = Some(("b".into(), ago(SILENT_WAIT)));
        assert!(sent.silent("b") && !sent.silent("a"));
        sent.loaded();
        assert_eq!(sent.cover("b", false), (false, true), "it loaded after all");
        assert_eq!(sent.cover("b", true), (false, false));
        assert!(sent.unshown.is_none());
    }

    use super::*;

    /// A press answers the card drawn as it went down: not one not painted yet, another's, one opened
    /// whole since, nor after a press on no card.
    #[test]
    fn a_press_answers_the_card_its_frame_drew() {
        let look = |task, run, ticket, whole| (CardId { of: Subject::Task(task), run, ticket }, whole);
        let card = look(1, 1, 1, false);
        let kept = |painted| Sent { serial: 2, painted, carded: (2, Some(card.clone())), ..Default::default() };
        assert_eq!((kept(1).drawn_card(), kept(2).drawn_card()), (None, Some(&card)));
        let pressed = |card| Sent { pressed_card: card, ..Default::default() };
        assert!(pressed(Some(card.clone())).pressed_on(&card));
        for other in [look(2, 1, 1, false), look(1, 2, 1, false), look(1, 1, 2, false), look(1, 1, 1, true)] {
            assert!(!pressed(Some(card.clone())).pressed_on(&other), "{other:?}");
        }
        assert!(!pressed(None).pressed_on(&card), "a press on no card");
    }

    #[test]
    fn only_a_gif_of_frames_plays() {
        let gif = |bytes: &[u8]| gpui::Image::from_bytes(gpui::ImageFormat::Gif, bytes.to_vec());
        assert!(animated(&gif(include_bytes!("../../../scripts/shots/chat-page-gif/repos/app/sweep.gif"))));
        // A 1x1 GIF: one frame, its one control block.
        let still = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff\x21\xf9\x04\x01\x00\x00\x00\x00\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00\x3b";
        assert!(!animated(&gif(still)));
        assert!(!animated(&gpui::Image::from_bytes(gpui::ImageFormat::Png, b"\x21\xf9\x04\x21\xf9\x04".to_vec())));
    }

    #[test]
    fn the_page_loads_nothing_and_runs_only_its_own_script() {
        let page = document("abc");
        assert!(page.contains("default-src 'none'; script-src 'nonce-abc'; style-src 'nonce-abc'"));
        assert!(!page.contains("{{"), "every part filled in");
        // Its colours are the theme's (`theme_vars`): a stylesheet writes only the wins' neon.
        let css =
            concat!(include_str!("../assets/conversation/mockup.css"), include_str!("../assets/conversation/page.css"));
        let code: String = css.split("/*").map(|part| part.split_once("*/").map_or(part, |(_, code)| code)).collect();
        let hex = |rest: &'static str| {
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_').unwrap_or(rest.len());
            let word = &rest[..end];
            (matches!(word.len(), 3 | 4 | 6 | 8) && word.bytes().all(|b| b.is_ascii_hexdigit())).then_some(word)
        };
        let own: Vec<_> = code.leak().split('#').skip(1).filter_map(hex).collect();
        assert_eq!(own, ["22e6ff", "a45cff", "ff2e97", "eafcff"], "a colour by value: name it in `theme_vars`");
        for used in page.split("var(--").skip(1) {
            let name = used.split([')', ',']).next().unwrap();
            assert!(page.contains(&format!("--{name}:")), "--{name} has no value");
        }
        // Model text goes in as text: the script never writes markup.
        let script = include_str!("../assets/conversation/page.js");
        for refused in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "eval(", "new Function"] {
            assert!(!script.contains(refused), "{refused}");
        }
        // No address the page could reach: no URL but the SVG namespace.
        let addresses = page.matches("://").count();
        assert_eq!(addresses, page.matches("http://www.w3.org/2000/svg").count(), "only the SVG namespace");
        assert!(url().starts_with("data:text/html;base64,"));
    }

    #[test]
    fn a_replys_links_are_numbered_in_the_order_the_page_draws_them() {
        let blocks =
            markdown::parse("See [a](https://a.example) and https://b.example.\n\n- [c](https://c.example)", None);
        let mut links = Vec::new();
        let value = blocks_json(&blocks, &mut links, &|_| None);
        assert_eq!(links.len(), 3);
        assert_eq!(value[0]["s"][1]["a"], 0);
        assert!(matches!(&links[2], Target::Web(url) if url.contains("c.example")));
    }
}
