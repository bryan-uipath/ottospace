//! The new-task box as a page (`web_conversation`, web build): the conversation page's document in
//! its box mode (`boxEl`), the core's readout (`compose_readout`) under the field. The keys stay
//! the window's, as the conversation's composer: the page draws the core's draft. Until it painted,
//! the native box covers it. Design: `docs/ai/web-new-task.md`.

use std::rc::Rc;

use gpui::{Bounds, ExternalPaths, Pixels};
use ottospace_core::chat_page::{BoxChip, Draft, Foot, TaskBox, Tool};
use ottospace_core::commands::Command;

use super::*;
use crate::dictate::Spot;

/// The box page's key: each message it sends names it.
const KEY: &str = "box";

impl Workspace {
    /// The box on show is the page's to draw: the flag on, Chromium running, and a state the page
    /// draws. These stay native for now: ⌃G's editor, the tags' sheet, a quick note, a draft in the
    /// bar, ✎'s snapshots, a box pinned to another space, dictation's strip.
    pub(crate) fn box_page_draws(&self) -> bool {
        let m = &self.model;
        let snapshots = m.capture.as_ref().is_some_and(|draft| draft.boxed && !draft.materials.is_empty());
        let shown = m.compose_placed() || m.compose_centred() || self.box_page_idle();
        self.chat_page_on()
            && shown
            && !m.edits_compose()
            && m.compose_hint().is_none()
            && m.quick_pills().is_none()
            && m.bar_draft().is_none()
            && !snapshots
            && !(m.compose_space().is_some() && m.compose_elsewhere())
            && self.dictate_mic_state(Spot::Compose) != Some(true)
    }

    /// The box closed at an empty place's foot (`home::place_box`): its one line.
    fn box_page_idle(&self) -> bool {
        self.model.compose.is_none() && self.model.box_place().is_some()
    }

    /// The page painted the box as last pushed, at its size: it shows in place of the native one.
    pub(crate) fn box_page_shown(&self) -> bool {
        self.box_page_draws() && self.page_shown(ChatHost::Compose)
    }

    /// The box's page for the socket: as a conversation's (`snapshot`), and `shown`. No word.
    pub(crate) fn box_page_snapshot(&self) -> Value {
        let mut page = snapshot(self.chat_page_on(), &self.drawer.task_box.borrow(), [0., 0.]);
        page["shown"] = json!(self.box_page_shown());
        page
    }

    /// The box's page warm with the flag, painting while the box shows; told what changed.
    pub(crate) fn box_page_sync(&mut self, cx: &gpui::App) {
        let key = crate::commands::key_of(&cx.key_bindings().borrow(), Command::NewTask).unwrap_or_default();
        *self.drawer.task_box_key.borrow_mut() = key;
        let draws = self.box_page_draws();
        self.web.chat_sync(ChatHost::Compose, self.chat_page_on(), draws, None);
        self.box_page_push();
    }

    /// The box as the page draws it: closed, its line and ⌘N; open, the field and what is under it.
    fn box_foot(&self) -> Foot {
        let m = &self.model;
        let tools = || {
            let tool = |id, tip| Tool { id, tip };
            vec![
                tool("compose-attach", "Attach files · ⌘O"),
                tool("compose-pen", "Mark up a pane for it · ⌘⇧M"),
                tool("compose-editor", "Write it in your editor · ⌃G"),
                tool("compose-sheet", "Tags you can type · ⌘/"),
            ]
        };
        let Some(field) = m.compose.as_ref().and(m.field_of("compose")) else {
            let kept = m.kept_line().map(|line| line.lines().next().unwrap_or_default().to_string());
            return Foot {
                placeholder: "What needs doing?".into(),
                hint: self.drawer.task_box_key.borrow().clone(),
                task: Some(TaskBox { idle: true, lines: kept.into_iter().collect(), ..Default::default() }),
                ..Default::default()
            };
        };
        let u = |byte| field.utf16(byte);
        let (sel, keys) = (field.selection(), m.field().is_some_and(|(of, _)| of == "compose"));
        let draft = Draft {
            text: field.text().to_string(),
            sel: [u(sel.start), u(sel.end)],
            caret: u(field.cursor()),
            marked: field.marked().map(|r| [u(r.start), u(r.end)]),
            keys,
        };
        let folder = m.compose_folder().map(|folder| BoxChip {
            id: "compose-folder-clear".into(),
            text: format!("runs in {}", ottospace_core::transcript::clean(folder)),
        });
        let lines = m.compose_routine.then(|| crate::new_task::ROUTINE_SAYS.to_string());
        Foot {
            draft: Some(draft),
            placeholder: self.compose_placeholder(false).into(),
            hint: m.compose_status().unwrap_or_default(),
            images: m.compose_images().iter().map(|image| image.id().to_string()).collect(),
            mic: self.dictate_mic_state(Spot::Compose),
            start: Some("Start ↵".into()),
            task: Some(TaskBox {
                idle: false,
                lines: lines.into_iter().collect(),
                readout: m.compose_readout(),
                worktree: m.compose_worktree().map(|choice| choice.new),
                chips: folder.into_iter().collect(),
                tools: tools(),
                note: m.compose_note().map(str::to_string),
                tags: m.compose_spans().into_iter().map(|s| (u(s.range.start), u(s.range.end), s.mark)).collect(),
            }),
            ..Default::default()
        }
    }

    /// An action may have changed the box: the page told once this update is done.
    pub(crate) fn box_page_soon(&self, cx: &mut Context<Self>) {
        let mut sent = self.drawer.task_box.borrow_mut();
        if !sent.ready || std::mem::replace(&mut sent.due, true) {
            return;
        }
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            drop(this.update(cx, |this, _| {
                this.drawer.task_box.borrow_mut().due = false;
                this.box_page_push();
            }))
        });
    }

    /// The page told what changed in the box, at once; nothing while it has not loaded.
    pub(crate) fn box_page_push(&self) {
        if !self.chat_page_on() {
            return;
        }
        let foot = self.box_foot();
        let foot_json = serde_json::to_value(&foot).unwrap_or(Value::Null);
        let foot_text = foot_json.to_string();
        let mut sent = self.drawer.task_box.borrow_mut();
        if !sent.ready || sent.foot == foot_text {
            return;
        }
        let reset = sent.key != KEY;
        sent.serial += 1;
        if reset {
            sent.thumbs.clear();
            (sent.began, sent.fitted) = (sent.serial, false);
        }
        let mut patch = json!({
            "key": KEY,
            "revision": 0,
            "reset": reset,
            "serial": sent.serial,
            "order": [],
            "rows": {},
            "working": null,
            "still": crate::dial::calm(),
            "clear": true,
            "calm": crate::dial::calm(),
            "dropped": 0,
            "clicks": 0,
            "foot": foot_json,
        });
        // Each pasted image's thumbnail once, as the conversation's.
        let images = self.model.compose_images();
        sent.thumbs.retain(|id, _| images.iter().any(|image| image.id() == id));
        let mut thumbs = serde_json::Map::new();
        for image in images {
            if sent.thumbs.contains_key(image.id()) {
                continue;
            }
            let thumb = image_thumb(image);
            sent.thumbs.insert(image.id().to_string(), thumb.is_some());
            if let Some(thumb) = thumb {
                thumbs.insert(image.id().to_string(), json!(thumb));
            }
        }
        if !thumbs.is_empty() {
            patch["thumbs"] = Value::Object(thumbs);
        }
        let draft = patch["foot"]["draft"].to_string();
        if sent.draft != draft {
            (sent.draft, sent.draft_at) = (draft, sent.serial);
        }
        sent.foot = foot_text;
        sent.key = KEY.into();
        sent.view = Some(View { foot: Some(foot), ..Default::default() });
        drop(sent);
        self.web.chat_run(ChatHost::Compose, &format!("window.chat({patch})"));
        self.web.chat_frame(ChatHost::Compose);
    }

    /// What the box's page said since the last look, each read against what it shows and carried
    /// out as the user's: only the user's hand reaches it.
    pub(crate) fn box_page_heard(&mut self, window: &Window, cx: &mut Context<Self>) {
        let heard = self.web.chat_take(ChatHost::Compose);
        if heard.is_empty() {
            return;
        }
        for (message, at) in heard {
            if chat_page::ask(&message, &View::default(), "") == Ok(Ask::Ready) {
                *self.drawer.task_box.borrow_mut() = Sent { ready: true, ..Default::default() };
                self.web.chat_run(ChatHost::Compose, "window.__shown = true");
                continue;
            }
            self.box_page_push();
            let mut sent = self.drawer.task_box.borrow_mut();
            let empty = View::default();
            let asked = chat_page::ask(&message, sent.view.as_ref().unwrap_or(&empty), KEY);
            // A place in the draft measured on an older one (a key came between): dropped.
            let seen = serde_json::from_str::<Value>(&message).ok().and_then(|m| m["seen"].as_u64());
            let stale = matches!(asked, Ok(Ask::Press { .. } | Ask::Drag(_) | Ask::Caret { .. }))
                && seen.is_none_or(|seen| seen < sent.draft_at);
            sent.said = Some(at);
            drop(sent);
            match asked {
                Ok(_) if stale => {}
                // The user's acts only while the page draws the box: one queued as it closed does nothing.
                Ok(ask) if ask.reach() == Reach::Told || self.box_page_shown() => {
                    self.with_origin(Origin::User, |this| this.box_page_asked(ask, window, cx))
                }
                Ok(_) => {}
                Err(why) => log::warn!("the new-task box's page asked what it may not: {why}"),
            }
        }
        self.box_page_push();
        self.web.chat_frame(ChatHost::Compose);
        cx.notify();
    }

    /// One ask of the box's page, as the native control's click does it.
    fn box_page_asked(&mut self, ask: Ask, window: &Window, cx: &mut Context<Self>) {
        let byte = |this: &Self, at| this.model.field_of("compose").map_or(0, |field| field.byte(at));
        let act = |this: &mut Self, action, window: &Window, cx: &mut Context<Self>| {
            drop(this.dispatch(action, Origin::User, window, cx))
        };
        match ask {
            Ask::Controls(rects) => self.drawer.task_box.borrow_mut().rects = rects,
            Ask::Caret { up, down, .. } => self.field.borrow_mut().set_page_moves(up, down),
            Ask::Drew(serial) => self.page_drew(ChatHost::Compose, serial),
            Ask::Moving(on) => self.web.chat_moving(ChatHost::Compose, on),
            Ask::Press { at, count, shift } => {
                let edit = Edit::Click { at: byte(self, at), count, shift };
                act(self, Action::FieldEdit { edit }, window, cx)
            }
            Ask::Drag(to) => act(self, Action::FieldEdit { edit: Edit::Drag { to: byte(self, to) } }, window, cx),
            Ask::Open => self.new_task(window, cx),
            Ask::Pick { mark, n } => {
                let readout = self.drawer.task_box.borrow().view.as_ref().and_then(|view| {
                    let task = view.foot.as_ref()?.task.as_ref()?;
                    let row = task.readout.as_ref()?.rows.iter().find(|row| row.mark == mark)?;
                    Some(row.options.get(n)?.name.clone())
                });
                if let Some(name) = readout {
                    act(self, Action::ComposePick { mark, name }, window, cx)
                }
            }
            Ask::More(mark) => act(self, Action::ComposePicker { mark: Some(mark) }, window, cx),
            Ask::Worktree => act(self, Action::ComposeWorktree { new: None }, window, cx),
            Ask::Tool("compose-attach") => self.pick_files(window, cx),
            Ask::Tool("compose-pen") => act(self, Action::ComposePen, window, cx),
            Ask::Tool("compose-editor") => act(self, Action::EditorOpen, window, cx),
            Ask::Tool("compose-sheet") => act(self, Action::ComposeSheet, window, cx),
            Ask::Tool(_) => {}
            Ask::Chip(id) if id == "compose-folder-clear" => act(self, Action::ComposeFolderClear, window, cx),
            Ask::Chip(_) => {}
            Ask::ImageRemove(id) => act(self, Action::ImageRemove { id }, window, cx),
            Ask::Mic => self.dictate_toggle(window, cx),
            // Start starts: an open picker's list closes first, its row not taken.
            Ask::Start => {
                if self.model.picker_menu().is_some() {
                    act(self, Action::ComposePicker { mark: None }, window, cx);
                }
                act(self, Action::ComposeEnter, window, cx)
            }
            _ => {}
        }
    }

    /// The box as its page in place of `native` (`render_new_task_centred`, `place_box`), with the
    /// pointer, the input method and dropped files; its height the page's. Until the page painted,
    /// `native` covers it and lays it out; with no page, `native` alone.
    pub(crate) fn box_page_or(&self, native: impl IntoElement, cx: &mut Context<Self>) -> AnyElement {
        let ready = self.box_page_draws() && self.drawer.task_box.borrow().ready;
        let Some(page) = self.web.chat_body(ChatHost::Compose).filter(|_| ready) else {
            return native.into_any_element();
        };
        let shown = self.page_shown(ChatHost::Compose);
        let rects = if shown { self.drawer.task_box.borrow().rects.clone() } else { Vec::new() };
        let rect = |name: &str| rects.iter().find(|(id, _)| id == name).map(|(_, at)| *at);
        let (field, caret, whole) = (rect("talk:field"), rect("talk:caret"), rect("new-task-box"));
        // Its controls by the native ids (`compose_rects`, sneak): an image's × as the native chip's.
        let marks = rects.iter().filter(|(id, _)| !matches!(id.as_str(), "talk:field" | "talk:caret" | "new-task-box"));
        let marks = marks.map(|(id, at)| (id.replace("talk-image:", "compose-image:"), *at)).collect();
        // Its presses are the page's: not the dim's under it, which closes the box.
        let body = self.page_pointer(div().id("new-task-page"), ChatHost::Compose, cx).occlude().child(page);
        let body = body.child(self.controls.marks(marks)).child(self.controls.mark("new-task-centred"));
        let body = body.on_drop(cx.listener(|this, dropped: &ExternalPaths, window, cx| {
            this.compose_attach(dropped.paths(), this.input, window, cx);
        }));
        // The keys and the input method stay the window's, at the field the page drew.
        let active = self.model.field().is_some_and(|(of, _)| of == "compose");
        let (focus, entity, drawn) = (self.focus.clone(), cx.entity(), self.field.clone());
        let panel: Rc<_> = self.field.clone();
        let input = canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, _, window, cx| {
                let at = |[x, y, w, h]: [f32; 4]| {
                    gpui::Bounds::new(bounds.origin + gpui::point(px(x), px(y)), gpui::size(px(w), px(h)))
                };
                let field = field.map(at);
                if let Some(field) = field {
                    drawn.borrow_mut().set_page(field, caret.map(at));
                }
                // Where the content is: an ⌥-click over it references nothing.
                panel.borrow_mut().set_panel(bounds);
                if active {
                    window.handle_input(&focus, gpui::ElementInputHandler::new(field.unwrap_or(bounds), entity), cx);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        // Until slice 3 the lists are native, over the page: the tag's dropdown at the field, a
        // picker's at its `more ▾` (or its row's first option).
        let at = |[x, y, w, h]: [f32; 4]| div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
        let dropdown = (self.model.dropdown().zip(field)).map(|(menu, r)| at(r).child(self.render_dropdown(&menu, cx)));
        let picker = self.model.picker_menu().and_then(|menu| {
            let anchor = rect(&format!("picker:{}", menu.mark)).or_else(|| rect(&format!("read:{}:0", menu.mark)))?;
            Some(at(anchor).child(self.picker_list(&menu, true, cx)))
        });
        let body = body.child(input).children(dropdown).children(picker);
        // Painted: as tall as the page's box. Before: under the native box, at its size.
        let mark = crate::mark(&self.marks, crate::Mark::CentredBox);
        match (shown, whole) {
            (true, Some([_, y, _, h])) => div().relative().w_full().h(px(y + h)).flex().child(body).child(mark),
            _ => div().relative().w_full().child(div().absolute().inset_0().flex().child(body)).child(native),
        }
        .into_any_element()
    }
}
