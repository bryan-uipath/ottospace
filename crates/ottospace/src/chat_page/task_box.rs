//! The new-task box as a page (the web build): the conversation page's document in
//! its box mode (`boxEl`): the field, and under it a row of tools and dropdowns (`compose_choices`). The keys stay
//! the window's, as the conversation's composer: the page draws the core's draft. Until it painted,
//! the native box covers it. Design: `docs/ai/web-new-task.md`.

use gpui::ExternalPaths;
use ottospace_core::chat_page::{BoxChip, BoxPick, Draft, Foot, TaskBox};
use ottospace_core::commands::Command;
use ottospace_core::model::TAG_KEYS;
use ottospace_core::model::pickers::{ADD_MENU, ATTACHED_MENU, Attached, MORE_MENU};

use super::*;
use crate::dictate::Spot;

/// The box page's key: each message it sends names it.
const KEY: &str = "box";
const LINE: u16 = 20;
/// The page's height, whatever the box's: clipped to the box, so opening, closing or growing it never
/// resizes the page (a resize shows its last picture squashed until Chromium paints again).
const PAGE_HEIGHT: f32 = 640.;

/// The box's state its page is waited to paint (`Sent::cover`).
fn box_state(open: bool) -> &'static str {
    if open { "open" } else { "idle" }
}

impl Workspace {
    /// The box on show is the page's to draw: the flag on, Chromium running, and a state the page
    /// draws: all but ⌃G's editor (a terminal) and a draft in the bar.
    pub(crate) fn box_page_draws(&self) -> bool {
        let m = &self.model;
        let shown = m.compose_placed() || m.compose_centred() || self.box_page_idle();
        self.chat_page_on() && shown && !m.edits_compose() && m.bar_draft().is_none()
    }

    /// The box closed at an empty place's foot (`home::place_box`): its one line.
    fn box_page_idle(&self) -> bool {
        self.model.compose.is_none() && self.model.empty_place().is_some()
    }

    /// The page painted the box as last pushed, at its size: it shows in place of the native one.
    pub(crate) fn box_page_shown(&self) -> bool {
        self.box_page_draws() && self.web.chat_open(ChatHost::Compose) && self.box_page_painted()
    }

    /// The box is laid out but not drawn: its page loaded, not yet painted the state on show (`box_page_or`).
    pub(crate) fn box_page_unseen(&self) -> bool {
        let painted = self.box_page_painted();
        let sent = self.drawer.task_box.borrow();
        self.box_page_draws() && sent.ready && !painted && !sent.loading()
    }

    /// The page painted the box's state on show: open, a push of it open (`box_open`); closed, its idle line.
    fn box_page_painted(&self) -> bool {
        let open = self.model.compose.is_some();
        self.page_shown(ChatHost::Compose) && self.drawer.task_box.borrow().box_open == open
    }

    /// The box's page for the socket: as a conversation's (`snapshot`), and `shown`. No word.
    pub(crate) fn box_page_snapshot(&self) -> Value {
        let mut page = snapshot(self.chat_page_on(), &self.drawer.task_box.borrow(), [0., 0.]);
        page["shown"] = json!(self.box_page_shown());
        page["native_height"] = json!(
            self.drawer
                .task_box
                .borrow()
                .view
                .as_ref()
                .and_then(|v| v.foot.as_ref())
                .and_then(|f| f.task.as_ref())
                .and_then(|t| t.native_height)
        );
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
        let Some(field) = m.compose.as_ref().and(m.field_of("compose")) else {
            let kept = m.kept_line().map(|line| line.lines().next().unwrap_or_default().to_string());
            return Foot {
                placeholder: "What needs doing?".into(),
                hint: self.drawer.task_box_key.borrow().clone(),
                task: Some(TaskBox { idle: true, lines: kept.into_iter().collect(), ..Default::default() }),
                ..Default::default()
            };
        };
        let native = m.features.on(ottospace_core::features::Feature::NativeEditing);
        let u = |byte| field.utf16(byte);
        let (sel, keys) = (field.selection(), m.field().is_some_and(|(of, _)| of == "compose"));
        let draft = (!native).then(|| Draft {
            text: field.text().to_string(),
            sel: [u(sel.start), u(sel.end)],
            caret: u(field.cursor()),
            marked: field.marked().map(|r| [u(r.start), u(r.end)]),
            keys,
        });
        let quick = m.quick_pills().is_some();
        let picks = m.compose_shown().into_iter().map(|shown| BoxPick {
            mark: shown.mark,
            label: shown.label,
            set: shown.set,
            colour: shown
                .colour
                .map(|c| format!("#{:06x}", crate::look::hex(ottospace_core::theme::identity(Some(c))))),
        });
        // Pasted images are `images`, each with its thumbnail.
        let attached = m.compose_attached().into_iter().filter(|a| !matches!(a, Attached::Image(_)));
        let chips = attached.map(|attached| BoxChip {
            id: attached.id(),
            text: self.attached_text(&attached),
            crop: if let Attached::Snapshot(n) = attached { self.snapshot_crop(n) } else { None },
        });
        let goes = m.compose_space().filter(|_| m.compose_elsewhere()).map(|of| {
            let name = m.compose_joined().map_or_else(|| "a new workspace".into(), |_| m.space_title(&of));
            (format!("This task goes to {name}"), format!("Switch to {}", m.space_title(m.space())))
        });
        let when = m.compose_choices().and_then(|c| c.when);
        let images = m.compose_images();
        let call = m.compose_call();
        // Said in the note: the hint goes where there is no room.
        let asks = m.compose_asks();
        Foot {
            draft,
            placeholder: self.compose_placeholder(quick).into(),
            hint: m.compose_tip().filter(|_| asks.is_none()).unwrap_or_default(),
            images: images.iter().map(|image| image.id().to_string()).collect(),
            comments: images.iter().filter(|image| image.is_comment()).map(|image| image.id().to_string()).collect(),
            mic: self.dictate_mic_state(Spot::Compose),
            comment: true,
            start: Some(
                if quick { "File ↵" } else { crate::new_task::start_label(when.as_deref(), call.is_some()) }.into(),
            ),
            task: Some(TaskBox {
                idle: false,
                native_height: native.then(|| self.drawer.task_field_height.get().max(LINE)),
                lines: self.box_says().into_iter().collect(),
                picks: picks.collect(),
                chips: chips.collect(),
                caps: if m.compose_hint().is_some() { TAG_KEYS.to_vec() } else { Vec::new() },
                goes,
                note: asks.or_else(|| m.compose_note().map(str::to_string)),
                tags: if native {
                    Vec::new()
                } else {
                    m.compose_spans().into_iter().map(|s| (u(s.range.start), u(s.range.end), s.mark)).collect()
                },
                call,
            }),
            ..Default::default()
        }
    }

    /// Snapshot `n`'s thumbnail in the page: its id, once its picture is there (`snapshot_thumbs`), and the part marked.
    fn snapshot_crop(&self, n: u32) -> Option<(String, [f64; 4])> {
        let draft = self.model.capture.as_ref()?;
        let material = draft.materials.iter().find(|m| m.n == n)?;
        self.shots.get(&n)?.png.as_ref().filter(|png| png.bytes.len() <= MAX_PICTURE)?;
        let crop = ottospace_core::capture::crop(&material.marks.shapes).unwrap_or([0., 0., 1., 1.]);
        Some((format!("{}:{n}", draft.draft), crop))
    }

    /// The pictures of `foot`'s snapshots not sent yet, by id, as `data:` URLs.
    fn snapshot_thumbs(&self, sent: &mut std::collections::HashSet<String>, foot: &Foot) -> Vec<(String, Value)> {
        let chips = foot.task.iter().flat_map(|task| &task.chips);
        let ids: Vec<&String> = chips.filter_map(|chip| chip.crop.as_ref().map(|(id, _)| id)).collect();
        sent.retain(|id| ids.contains(&id));
        let new = ids.into_iter().filter(|id| sent.insert(id.to_string()));
        let picture = |id: &String| {
            let png = self.shots.get(&id.rsplit(':').next()?.parse().ok()?)?.png.as_ref()?;
            Some((id.clone(), json!(data_url("image/png", &png.bytes))))
        };
        new.filter_map(picture).collect()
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
        if self.model.compose.is_none() {
            self.drawer.task_field_height.set(0);
        }
        let foot = self.box_foot();
        let foot_json = serde_json::to_value(&foot).unwrap_or(Value::Null);
        let foot_text = foot_json.to_string();
        let mut sent = self.drawer.task_box.borrow_mut();
        // Opened or closed since: the wait for that state's paint is over (`box_page_or`).
        let state = box_state(self.model.compose.is_some());
        sent.unshown = sent.unshown.take().filter(|(of, _)| of == state);
        if !sent.ready || sent.foot == foot_text {
            return;
        }
        let reset = sent.key != KEY;
        sent.serial += 1;
        // Opened or closed: hidden until the page paints it, never its other state's last picture.
        let open = foot.task.as_ref().is_some_and(|task| !task.idle);
        let flipped = std::mem::replace(&mut sent.box_open, open) != open;
        let native = |foot: &Foot| foot.task.as_ref().is_some_and(|t| t.native_height.is_some());
        let changed = sent.view.as_ref().and_then(|v| v.foot.as_ref()).is_some_and(|old| native(old) != native(&foot));
        if reset || flipped || changed {
            sent.rects.clear();
            (sent.began, sent.fitted) = (sent.serial, false);
        }
        if reset {
            sent.thumbs.clear();
            sent.snapshots.clear();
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
        if let Some(thumbs) = new_thumbs(&mut sent.thumbs, self.model.compose_images()) {
            patch["thumbs"] = thumbs;
        }
        for (id, picture) in self.snapshot_thumbs(&mut sent.snapshots, &foot) {
            patch["thumbs"][id] = picture;
        }
        let draft = patch["foot"]["draft"].to_string();
        if sent.draft != draft {
            (sent.draft, sent.draft_at) = (draft, sent.serial);
        }
        sent.foot = foot_text;
        sent.key = KEY.into();
        sent.view = Some(View { foot: Some(foot), ..Default::default() });
        drop(sent);
        let mut script = format!("window.chat({patch})");
        if crate::chat_trace::on() {
            script = format!("window.__trace = true; window.__sent = {}; {script}", crate::chat_trace::now_us());
        }
        self.web.chat_run(ChatHost::Compose, &script);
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
                // Its wait goes on: a native box already shown stays until the page paints.
                let mut sent = self.drawer.task_box.borrow_mut();
                let unshown = sent.unshown.take();
                *sent = Sent { ready: true, unshown, ..Default::default() };
                drop(sent);
                self.web.chat_run(ChatHost::Compose, "window.__shown = true");
                continue;
            }
            self.box_page_push();
            let mut sent = self.drawer.task_box.borrow_mut();
            let empty = View::default();
            let asked = chat_page::ask(&message, sent.view.as_ref().unwrap_or(&empty), KEY);
            // A place in the draft measured on an older one (a key came between): dropped.
            let seen = serde_json::from_str::<Value>(&message).ok().and_then(|m| m["seen"].as_u64());
            if matches!(asked, Ok(Ask::Controls(_))) && seen.is_none_or(|n| n < sent.began) {
                continue;
            }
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
            Ask::ImageRemove(id) => act(self, Action::ImageRemove { id }, window, cx),
            Ask::Mic => self.dictate_toggle(window, cx),
            // The rest as the native controls' labels (`activate_drawer`), by their ids.
            Ask::More(mark) => drop(self.activate_drawer("picker", &mark.to_string(), window, cx)),
            Ask::Over(marks) => act(self, Action::ComposeMore { marks }, window, cx),
            Ask::Sheet => act(self, Action::ComposeSheet, window, cx),
            Ask::Tag(mark) => act(self, Action::ComposeTag { mark }, window, cx),
            Ask::Switch => act(self, Action::ComposeHere, window, cx),
            Ask::Comment => {
                if let Err(why) = self.comment_start(Origin::User, false, window, cx) {
                    self.broke(why);
                }
            }
            Ask::Chip(id) => {
                let (kind, name) = id.split_once(':').unwrap_or((&id, ""));
                drop(self.activate_drawer(kind, name, window, cx))
            }
            Ask::Start => drop(self.activate_drawer("compose-start", "", window, cx)),
            _ => {}
        }
    }

    /// The box as its page in place of the native one (`render_new_task_centred`, `place_box`),
    /// with the pointer, the input method and dropped files; its height the page's box's. Until the page
    /// painted, the native box lays it out, unseen; with no page, it alone.
    pub(crate) fn box_page_or<E: IntoElement>(
        &self,
        native: impl FnOnce(&Self, &mut Context<Self>) -> E,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let draws = self.box_page_draws();
        let ready = draws && self.drawer.task_box.borrow().ready;
        let (open, shown) = (self.model.compose.is_some(), self.box_page_painted());
        // Not painted in `COVER_WAIT`: the native box shows meanwhile, never one unseen that takes the keys.
        let (late, begins) = self.drawer.task_box.borrow_mut().cover(box_state(open), shown || !draws);
        if begins {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(super::COVER_WAIT).await;
                drop(this.update(cx, |_, cx| cx.notify()));
            })
            .detach();
        }
        let Some(page) = self.web.chat_body(ChatHost::Compose, shown).filter(|_| ready && !late) else {
            return native(self, cx).into_any_element();
        };
        let rects = if shown { self.drawer.task_box.borrow().rects.clone() } else { Vec::new() };
        let rect = |name: &str| rects.iter().find(|(id, _)| id == name).map(|(_, at)| *at);
        let (field, caret, whole) = (rect("talk:field"), rect("talk:caret"), rect("new-task-box"));
        // Its controls by the native ids (`compose_rects`, sneak): an image's × as the native chip's.
        let marks = rects.iter().filter(|(id, _)| !matches!(id.as_str(), "talk:field" | "talk:caret" | "new-task-box"));
        let marks = marks.map(|(id, at)| (id.replace("talk-image:", "compose-image:"), *at)).collect();
        // The open box's: its closed line is no box (`overlays.box`).
        // Its presses are the page's: not the dim's under it, which closes the box.
        let page = div().absolute().top_0().left_0().w_full().h(px(PAGE_HEIGHT)).child(page);
        let page = div().relative().size_full().overflow_hidden().child(page);
        let body =
            self.page_pointer(div().id("new-task-page").size_full(), ChatHost::Compose, cx).occlude().child(page);
        let body =
            body.child(self.controls.marks(marks)).when(open, |b| b.child(self.controls.mark("new-task-centred")));
        let attach = |this: &mut Self, dropped: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>| {
            this.compose_attach(dropped.paths(), this.input, window, cx);
        };
        let body = body.on_drop(cx.listener(attach));
        // The keys and the input method stay the window's, at the field the page drew.
        let slot = field.filter(|_| open && self.model.features.on(ottospace_core::features::Feature::NativeEditing));
        // Until slice 3 the lists are native, over the page: the tag's dropdown at the field, a
        // picker's at its dropdown, or (none drawn) the field.
        let at = |[x, y, w, h]: [f32; 4]| div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h));
        let dropdown = (self.model.dropdown().zip(field)).map(|(menu, r)| at(r).child(self.render_dropdown(&menu, cx)));
        let picker = self.model.picker_menu().and_then(|menu| {
            let own = match menu.mark {
                ADD_MENU => rect("compose-attach"),
                mark => rect(&format!("picker:{mark}")),
            };
            // One with no room in the row hangs from "…"; the attachments', once few, from +.
            let other =
                if menu.mark == ATTACHED_MENU { "compose-attach".into() } else { format!("picker:{MORE_MENU}") };
            let anchor = own.or_else(|| rect(&other)).or(field)?;
            // Rightward from its picker, else leftward, clear of the box's edge.
            let right = whole.is_some_and(|[x, _, w, _]| anchor[0] + crate::new_task::PICKER_WIDTH > x + w);
            Some(at(anchor).child(self.picker_list(&menu, right, cx)))
        });
        // Dictation's ring round the field, and its strip over the row under it, as the native box's.
        let ring = field.zip(self.dictate_ring(Spot::Compose)).map(|(r, ring)| at(r).child(ring));
        let strip = rect("compose-edge").zip(self.dictate_strip(Spot::Compose, cx));
        let strip = strip.map(|(r, strip)| at(r).flex().occlude().bg(rgb(theme::BACKGROUND)).child(strip));
        let body = if let Some([x, y, w, h]) = slot {
            let panel = self.field.clone();
            let owner = cx.entity().downgrade();
            // A sibling of the page's pointer target. Only GPUI handles input inside the slot.
            let editor = div()
                .absolute()
                .left_0()
                .top_0()
                .w_full()
                .flex()
                .items_start()
                .text_size(px(14.))
                .line_height(px(LINE as f32))
                .child(self.render_field_of("compose", self.compose_placeholder(false), cx))
                .on_children_prepainted(move |children, _, cx| {
                    let Some(child) = children.first() else { return };
                    let height = f32::from(child.size.height).round() as u16;
                    if height == 0 {
                        return;
                    }
                    let _ = owner.update(cx, |this, cx| {
                        if this.drawer.task_field_height.replace(height) != height {
                            this.box_page_soon(cx);
                        }
                    });
                });
            div()
                .relative()
                .size_full()
                .child(body)
                .child(
                    canvas(move |bounds, _, _| panel.borrow_mut().set_panel(bounds), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .child(
                    at([x, y, w, h])
                        .id("native-task-field")
                        .on_drop(cx.listener(attach))
                        .occlude()
                        .overflow_hidden()
                        .child(editor),
                )
                .children(ring)
                .children(strip)
                .children(dropdown)
                .children(picker)
                .into_any_element()
        } else {
            body.child(self.page_input("compose", field, caret, true, cx))
                .children(ring)
                .children(strip)
                .children(dropdown)
                .children(picker)
                .into_any_element()
        };
        // Painted: as tall as the page's box. Before: laid out by the native box, both unseen until the
        // page paints (a frame or two): no flash of the native box's look, nor the page's last picture.
        let mark = open.then(|| crate::mark(&self.marks, crate::Mark::CentredBox));
        match (shown, whole) {
            (true, Some([_, y, _, h])) => div().relative().w_full().h(px(y + h)).flex().child(body).children(mark),
            _ => div()
                .relative()
                .w_full()
                .opacity(0.)
                .child(div().absolute().inset_0().flex().child(body))
                .child(native(self, cx)),
        }
        .into_any_element()
    }
}
