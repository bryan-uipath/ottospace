//! The conversation drawer's transcript as a page of ottospace's own (`web_conversation` flag, web
//! build): the core's view of it (`ottospace_core::chat_page`), replies' markdown as the native
//! drawer parses it, pushed to the page as it changes, row by row; and what the page asks back.
//! The page is built into the app (`assets/conversation`), loads nothing, and speaks only through
//! the closed set `chat_page::ask` reads. Design: `docs/ai/web-conversation.md`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use gpui::{
    AnyElement, Context, CursorStyle, InteractiveElement, IntoElement, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, ScrollWheelEvent, StatefulInteractiveElement, Styled, Window, div, px,
};
use ottospace_core::Origin;
use ottospace_core::chat_page::{self, Ask, Row, View};
use ottospace_core::features::Feature;
use ottospace_core::links::Target;
use ottospace_core::talk::Subject;
use serde_json::{Value, json};

use crate::Workspace;
use crate::conversation::{Links, divider, notice_text};
use crate::markdown::{self, Block, Span};
use crate::web::Pointer;

/// The page: its HTML with the mockup's look (`mockup.css`, verbatim), its layout and its script,
/// one document, under a policy that loads nothing and runs only its own script and styles.
// Opened by Chromium's side, a build with `--features web`, alone; and the tests.
#[cfg_attr(not(feature = "web"), allow(dead_code))]
fn document(nonce: &str) -> String {
    include_str!("../assets/conversation/page.html")
        .replace("{{MOCKUP_CSS}}", include_str!("../assets/conversation/mockup.css"))
        .replace("{{PAGE_CSS}}", include_str!("../assets/conversation/page.css"))
        .replace("{{PAGE_JS}}", include_str!("../assets/conversation/page.js"))
        .replace("{{NONCE}}", nonce)
}

/// The page's one address: a `data:` URL of `document`, its nonce new for each run of the app.
// As `document`.
#[cfg_attr(not(feature = "web"), allow(dead_code))]
pub(crate) fn url() -> &'static str {
    use base64::Engine;
    static URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    URL.get_or_init(|| {
        let nonce = crate::marks::new_uid();
        format!("data:text/html;base64,{}", base64::engine::general_purpose::STANDARD.encode(document(&nonce)))
    })
}

/// What the page was last sent, and what it said back.
#[derive(Default)]
pub(crate) struct Sent {
    /// The page loaded and asked for the view: before then, nothing is sent.
    ready: bool,
    /// What the view was made from last (`signature`): the same, and nothing is made or sent.
    signature: Option<u64>,
    key: String,
    /// Each row's JSON as sent, by id.
    rows: HashMap<u64, String>,
    view: Option<View>,
    /// Each reply's links, in the order its page lists them.
    links: HashMap<u64, Vec<Target>>,
    /// Where the page drew its controls (`Ask::Controls`).
    rects: Vec<(String, [f32; 4])>,
}

/// `blocks` as the page draws them; each link's target pushed to `links`, its number in the span.
fn blocks_json(blocks: &[Block], links: &mut Vec<Target>) -> Value {
    Value::Array(blocks.iter().map(|block| block_json(block, links)).collect())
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

fn block_json(block: &Block, links: &mut Vec<Target>) -> Value {
    match block {
        Block::Para(spans) => json!({ "k": "p", "s": spans_json(spans, links) }),
        Block::Heading { level, spans, .. } => json!({ "k": "h", "l": level, "s": spans_json(spans, links) }),
        Block::Code { label, shown, more, .. } => json!({ "k": "code", "label": label, "text": shown, "more": more }),
        Block::Quote { blocks, .. } => json!({ "k": "quote", "b": blocks_json(blocks, links) }),
        Block::List { start, items } => {
            let items: Vec<Value> =
                items.iter().map(|item| json!({ "task": item.task, "b": blocks_json(&item.blocks, links) })).collect();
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
        Block::Image { alt, .. } => json!({ "k": "img", "alt": alt }),
        Block::Rule => json!({ "k": "hr" }),
        Block::Footnotes(notes) => {
            let notes: Vec<Value> =
                notes.iter().map(|note| json!({ "n": note.n, "b": blocks_json(&note.blocks, links) })).collect();
            json!({ "k": "notes", "notes": notes })
        }
        Block::Cut { blocks } => json!({ "k": "cut", "blocks": blocks }),
    }
}

impl Workspace {
    /// The transcript is the page: the flag is on and Chromium runs (the web build).
    pub(crate) fn chat_page_on(&self) -> bool {
        self.on(Feature::WebConversation) && self.web.running()
    }

    /// The conversation the drawer draws natively now, if the page should show it.
    pub(crate) fn chat_page_subject(&self) -> Option<Subject> {
        let subject = self.model.talk.as_ref().filter(|talk| talk.open).map(|talk| talk.task.clone())?;
        (self.chat_page_on() && self.is_native(&subject)).then_some(subject)
    }

    /// What the view of `subject` is made from: its rows' looks, what the user opened, the turn.
    fn signature(&self, subject: &Subject, still: bool) -> Option<u64> {
        let chat = self.model.chat(subject)?;
        let look = self.drawer.looks.get(subject);
        let t = &chat.transcript;
        let mut hasher = std::hash::DefaultHasher::new();
        crate::talk::key(subject).hash(&mut hasher);
        for item in t.items() {
            let (bytes, state, streaming) = item.look();
            let opened = look.map(|look| (look.opened(item.id), look.row_open(item.id)));
            (item.id, bytes, state.map(|state| state as u8), streaming, opened).hash(&mut hasher);
        }
        let turn = t.turn.as_ref().map(|turn| (turn.since, turn.tool.clone(), turn.tokens));
        let verb = turn.as_ref().map(|(since, tool, _)| {
            ottospace_core::working::line(tool.as_deref(), *since, crate::now_ms(), crate::dial::calm())
        });
        (t.dropped, turn, verb, still, chat.drilled().map(|face| face.id.clone())).hash(&mut hasher);
        Some(hasher.finish())
    }

    /// Sends the page what changed in `subject`'s view since it was last sent: each row whose JSON
    /// differs, the order of all, the working line. Nothing while the page has not loaded.
    fn chat_page_push(&self, subject: &Subject) {
        let t0 = crate::chat_trace::now_us();
        let still = self.working_still(subject);
        let signature = self.signature(subject, still);
        let mut sent = self.drawer.page.borrow_mut();
        if !sent.ready || signature.is_none() || sent.signature == signature {
            return;
        }
        crate::chat_trace::mark_at("push_begin", t0, json!({ "sig_us": crate::chat_trace::now_us() - t0 }));
        let Some(chat) = self.model.chat(subject) else { return };
        let look = self.drawer.looks.get(subject);
        let repo = self.repo_of(subject);
        let drilled = chat.drilled().map(|face| face.id.clone());
        let (group_open, row_open) =
            (|id: u64| look.is_some_and(|look| look.opened(id)), |id: u64| look.is_some_and(|look| look.row_open(id)));
        let view = chat_page::view(
            &chat.transcript,
            &chat_page::Look {
                group_open: &group_open,
                row_open: &row_open,
                drilled: drilled.as_deref(),
                repo: repo.as_deref(),
                now: crate::now_ms(),
                calm: crate::dial::calm(),
                still,
            },
        );
        crate::chat_trace::mark("push_view", json!({ "rows": view.rows.len() }));
        let key = crate::talk::key(subject);
        let reset = sent.key != key;
        if reset {
            sent.rows.clear();
            sent.links.clear();
        }
        let mut changed = serde_json::Map::new();
        let mut order = Vec::new();
        let mut links = HashMap::new();
        for row in &view.rows {
            let (id, value) = self.row_json(subject, row, &mut links);
            order.push(id);
            let text = value.to_string();
            if sent.rows.get(&id) != Some(&text) {
                changed.insert(id.to_string(), value);
                sent.rows.insert(id, text);
            }
        }
        sent.rows.retain(|id, _| order.contains(id));
        sent.links = links;
        let patch = json!({
            "key": key,
            "reset": reset,
            "order": order,
            "rows": changed,
            "working": view.working,
            "still": view.still,
            "dropped": view.dropped,
        });
        (sent.key, sent.signature, sent.view) = (key, signature, Some(view));
        drop(sent);
        // The send's time, stamped before it: the page's report pairs with it (clock bound).
        let script = format!("window.__sent = {}; window.chat({patch})", crate::chat_trace::now_us());
        let changed = patch["rows"].as_object().map_or(0, |rows| rows.len());
        crate::chat_trace::mark("push_json", json!({ "bytes": script.len(), "changed": changed }));
        self.web.chat_run(&script);
        crate::chat_trace::mark("push_sent", json!({}));
    }

    /// `row` as the page draws it, by its id: a reply's markdown parsed as the native drawer's, a
    /// notice's fixed words.
    fn row_json(&self, subject: &Subject, row: &Row, links: &mut HashMap<u64, Vec<Target>>) -> (u64, Value) {
        let mut value = serde_json::to_value(row).unwrap_or(Value::Null);
        let id = match row {
            Row::You { id, .. } | Row::Say { id, .. } | Row::Group { id, .. } => *id,
            Row::Note { id, .. } | Row::Notice { id, .. } | Row::Denied { id, .. } => *id,
            Row::Call(call) => call.id,
        };
        match row {
            Row::Say { id, text, .. } => {
                let parsed = self.drawer.looks.get(subject).and_then(|look| look.blocks(*id));
                let blocks = parsed.unwrap_or_else(|| std::rc::Rc::new(markdown::parse(text, None)));
                let mut targets = Vec::new();
                value["blocks"] = blocks_json(&blocks, &mut targets);
                links.insert(*id, targets);
                // The words are in the blocks.
                value.as_object_mut().map(|row| row.remove("text"));
            }
            // A divider says one word on a rule; another notice, its sentence.
            Row::Notice { notice, .. } => {
                let word = divider(notice).map(|(word, _)| word);
                value["text"] = json!(word.map_or_else(|| notice_text(notice), str::to_string));
                value["divider"] = json!(word.is_some());
            }
            _ => {}
        }
        (id, value)
    }

    /// The page in the drawer, in place of the native rows, with the pointer handed to it (only
    /// the user's hand). None while it is not open or has not loaded: the native rows draw meanwhile.
    pub(crate) fn chat_page_body(&self, subject: &Subject, cx: &mut Context<Self>) -> Option<AnyElement> {
        // The flag turned off: the page is hidden, the native rows draw.
        if !self.chat_page_on() || !self.drawer.page.borrow().ready {
            return None;
        }
        let page = self.web.chat_body()?;
        self.chat_page_push(subject);
        // Prototype: each frame of the app's is one of the page's too.
        self.web.chat_begin_frame();
        let send = |this: &mut Self, at, pointer, modifiers| {
            if this.input == Origin::User && this.model.annotated().is_none() {
                this.web.chat_pointer(at, pointer, modifiers);
                this.web.chat_begin_frame();
            }
        };
        let rects = self.drawer.page.borrow().rects.clone();
        // As a web pane's (`web_body`): no page cursor while a click captures.
        let cursor = if self.model.annotated().is_none() { self.web.chat_cursor() } else { CursorStyle::Arrow };
        let release = move |this: &mut Self, e: &gpui::MouseUpEvent| {
            crate::chat_trace::mark("up", json!({}));
            send(this, e.position, Pointer::Release { button: e.button, clicks: e.click_count }, e.modifiers);
            crate::chat_trace::mark("up_sent", json!({}));
        };
        // The left button only: Chromium's menu (Reload, Inspect) has no place in the transcript.
        let left = MouseButton::Left;
        let body = div()
            .id("chat-page")
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .cursor(cursor)
            .on_mouse_down(
                left,
                cx.listener(move |this, e: &MouseDownEvent, _, _| {
                    send(this, e.position, Pointer::Press { button: e.button, clicks: e.click_count }, e.modifiers)
                }),
            )
            .on_mouse_up(left, cx.listener(move |this, e, _, _| release(this, e)))
            // Let go outside the drawer: a selection the page started still ends.
            .on_mouse_up_out(left, cx.listener(move |this, e, _, _| release(this, e)));
        let body = body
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
            .child(page)
            .child({
                let seq = self.web.chat_seq();
                let paint = move |_, _, _: &mut Window, _: &mut gpui::App| {
                    crate::chat_trace::mark("chat_gpaint", json!({ "seq": seq }))
                };
                gpui::canvas(|_, _, _| {}, paint).absolute().size_0()
            })
            .child(self.controls.marks(rects));
        Some(body.into_any_element())
    }

    /// What the page said since the last look, each read against what it shows (`chat_page::ask`)
    /// and carried out as the user's: only the user's hand reaches it.
    pub(crate) fn chat_page_heard(&mut self, window: &Window, cx: &mut Context<Self>) {
        let heard = self.web.chat_take();
        if heard.is_empty() {
            return;
        }
        crate::chat_trace::mark("heard", json!({ "n": heard.len() }));
        let subject = self.chat_page_subject();
        let key = subject.as_ref().map(crate::talk::key).unwrap_or_default();
        for message in heard {
            // Loaded (again), the drawer open or not: everything is sent anew.
            if chat_page::ask(&message, &View::default(), "") == Ok(Ask::Ready) {
                *self.drawer.page.borrow_mut() = Sent { ready: true, ..Default::default() };
                if crate::chat_trace::on() {
                    self.web.chat_run("window.__trace = true");
                    for _ in 0..20 {
                        self.web.chat_run(&format!("window.__ping({})", crate::chat_trace::now_us()));
                    }
                }
                continue;
            }
            let Some(subject) = subject.clone() else { continue };
            let sent = self.drawer.page.borrow();
            let empty = View::default();
            let asked = chat_page::ask(&message, sent.view.as_ref().unwrap_or(&empty), &key);
            drop(sent);
            match asked {
                Ok(Ask::Ready) => {}
                Ok(Ask::Group(id)) => {
                    self.toggle_group(&subject, id, cx);
                    crate::chat_trace::mark("toggled", json!({}));
                }
                Ok(Ask::Row(id)) => self.toggle_row(&subject, id, cx),
                Ok(Ask::Link { id, n, cmd }) => {
                    let target = self.drawer.page.borrow().links.get(&id).and_then(|links| links.get(n).cloned());
                    if let Some(target) = target {
                        self.with_origin(Origin::User, |this| {
                            this.open_link(&Links::Chat(subject.clone()), &target, cmd, window, cx)
                        });
                    }
                }
                Ok(Ask::Controls(rects)) => self.drawer.page.borrow_mut().rects = rects,
                Err(why) => log::warn!("the conversation page asked what it may not: {why}"),
            }
        }
        // Prototype (F1): what the page asked changes the view now, not at the next frame.
        if std::env::var_os("OTTOSPACE_CHAT_PUSH_NOW").is_some()
            && let Some(subject) = self.chat_page_subject()
        {
            self.chat_page_push(&subject);
        }
        cx.notify();
    }
}

/// The page's state for the socket: never a word, only that it is on and what it drew.
pub(crate) fn snapshot(on: bool, sent: &RefCell<Sent>) -> Value {
    let sent = sent.borrow();
    let rows = sent.view.as_ref().map(|view| {
        let count = |kind: fn(&Row) -> bool| view.rows.iter().filter(|row| kind(row)).count();
        json!({
            "groups": count(|row| matches!(row, Row::Group { .. })),
            "open": count(|row| matches!(row, Row::Group { open: true, .. })),
            "calls": count(|row| matches!(row, Row::Call(_))),
            "says": count(|row| matches!(row, Row::Say { .. })),
            "working": view.working.is_some(),
        })
    });
    json!({ "on": on, "ready": sent.ready, "rows": rows, "controls": sent.rects.len() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_loads_nothing_and_runs_only_its_own_script() {
        let page = document("abc");
        assert!(page.contains("default-src 'none'; script-src 'nonce-abc'; style-src 'nonce-abc'"));
        assert!(!page.contains("{{"), "every part filled in");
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
        let value = blocks_json(&blocks, &mut links);
        assert_eq!(links.len(), 3);
        assert_eq!(value[0]["s"][1]["a"], 0);
        assert!(matches!(&links[2], Target::Web(url) if url.contains("c.example")));
    }
}
