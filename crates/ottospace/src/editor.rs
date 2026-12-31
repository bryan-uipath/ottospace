//! Shell half of ⌃G: the editor on a draft (`model::editor`), a file viewer's with no pane, drawn
//! in the drawer where the conversation was, over the new-task box, or alone on the display (`zen`).

use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, ScrollWheelEvent, Window, div, point, prelude::*, px};
use ottospace_core::model::editor::{DRAFT, Target};
use ottospace_core::{Action, theme};

use crate::look::rgb;
use crate::{FILL_ICONS, TOP_BAR, TRAFFIC_LIGHTS, Workspace, ui};

/// The text's column while the editor is alone on the display: a page's width, not the display's.
const ZEN_WIDTH: f32 = 800.;

/// At start: a draft a crash of an older build left for `$EDITOR` in `<home>/drafts` is deleted, its
/// ottospace gone. A running one's is left alone.
pub fn sweep() {
    let Some(dir) = crate::config::get().home.as_ref().map(|home| home.join("drafts")) else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let pid = name.to_str().and_then(|name| name.split('-').next()).and_then(|pid| pid.parse::<i32>().ok());
        // SAFETY: a signal 0 only asks whether the process is there.
        let alive = pid.is_some_and(|pid| pid > 0 && unsafe { libc::kill(pid, 0) } == 0);
        if !alive && entry.file_type().is_ok_and(|kind| !kind.is_dir()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

impl Workspace {
    /// The editor's body, where it is drawn: what it edits and its Back, its text (a click
    /// gives it the keyboard), and a line while a request waits.
    pub(crate) fn editor_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let (what, chat) = match self.model.editing.as_ref().map(|editing| &editing.target) {
            Some(Target::Compose) => ("Editing the new task", None),
            Some(Target::Chat(subject)) => ("Editing message", self.model.chat(subject)),
            // A comment's is in its inset.
            Some(Target::Comment) | None => ("Editing message", None),
        };
        let done = ui::button("editor-done", ui::Button::Secondary("Back  ⌃G".into()), ui::State::Rest)
            .child(self.controls.mark("talk:editor-done".to_string()))
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.editor_end(window, cx);
            }));
        let zen = self.model.editor_zen;
        let alone = match zen {
            true => Some(self.zen_button(cx).into_any_element()),
            // On the rail's display, or in its pane's zen, the key is the pane's.
            false => (!self.model.editor_away()).then(|| self.editor_zen_button(cx)),
        };
        let note = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            // Alone, it is the window's top row: clear of its lights.
            .when(zen, |d| d.h(px(TOP_BAR)).pl(px(TRAFFIC_LIGHTS)).bg(rgb(theme::RAISED)))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(div().flex_1().min_w_0().truncate().child(format!("{what} · not sent")))
            .children(alone)
            .child(done);
        // A request of the conversation edited: said, answered in the conversation once the editor closes.
        let waits = chat.and_then(|chat| self.model.waiting_agents(&chat.subject)).map(|who| {
            div()
                .relative()
                .flex_none()
                .px_3()
                .py_1()
                .when(zen, |d| d.w_full().max_w(px(ZEN_WIDTH)).mx_auto())
                .text_xs()
                .text_color(rgb(theme::WARNING))
                .child(self.controls.mark("talk:editor-waits".to_string()))
                .child(format!("{who} for your answer: close the editor to see the request"))
        });
        let text = div()
            .id("editor-text")
            .relative()
            .flex_1()
            .min_h_0()
            .when(zen, |d| d.w_full().max_w(px(ZEN_WIDTH)).mx_auto().pt_4())
            .child(self.viewer_body(DRAFT, "", cx))
            .child(self.controls.mark("talk:editor-text".to_string()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.editor_click(window, cx);
                    cx.stop_propagation();
                }),
            );
        // Alone: the wheel in the margins beside the column scrolls it too.
        let list = self.viewers.get(&DRAFT).map(|view| view.handle()).filter(|_| zen);
        let body = div().id("editor-body").flex_1().min_h_0().flex().flex_col().child(note).child(text).children(waits);
        body.when_some(list, |d, list| {
            d.on_scroll_wheel(cx.listener(move |_, e: &ScrollWheelEvent, window, cx| {
                let (area, at) = (list.bounds(), list.offset());
                if e.position.y < area.top() || (area.left()..area.right()).contains(&e.position.x) {
                    return;
                }
                let y = at.y + e.delta.pixel_delta(window.line_height()).y;
                list.set_offset(point(at.x, y.clamp(-list.max_offset().height, px(0.))));
                cx.notify();
            }))
        })
        .into_any_element()
    }

    /// The editor alone on the display, beside ⌘⇧↵.
    fn editor_zen_button(&self, cx: &mut Context<Self>) -> AnyElement {
        self.zen_icon("talk:editor-zen", FILL_ICONS[0], "Zen: the editor alone · ⌘⇧↵", cx)
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.editor_expand(window, cx);
            }))
            .into_any_element()
    }

    /// The expand button: the keyboard in the editor, then the editor alone.
    pub(crate) fn editor_expand(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.editor_click(window, cx);
        if self.model.editor_keys() {
            self.dispatch(Action::Zen, self.input, window, cx);
        }
    }

    /// Back: the text back in its draft.
    pub(crate) fn editor_end(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.editor_click(window, cx);
        if self.model.editor_keys() {
            self.dispatch(Action::EditorOpen, self.input, window, cx);
        }
    }

    /// A click on the editor: the keyboard goes there, in the drawer.
    pub(crate) fn editor_click(&mut self, window: &Window, cx: &mut Context<Self>) {
        let chat = self.model.editing.as_ref().is_some_and(|editing| matches!(editing.target, Target::Chat(_)));
        if chat && !self.model.editor_keys() {
            self.dispatch(Action::Leave, self.input, window, cx);
            self.dispatch(Action::TalkKeys { on: true }, self.input, window, cx);
        }
        cx.notify();
    }

    /// What the state reply says of the editor: what it edits and whether it has the keyboard.
    /// Never the text.
    pub(crate) fn editor_snapshot(&self) -> serde_json::Value {
        let Some(editing) = &self.model.editing else { return serde_json::Value::Null };
        let target = match &editing.target {
            Target::Chat(subject) => crate::talk::key(subject),
            Target::Compose => "compose".into(),
            Target::Comment => "comment".into(),
        };
        serde_json::json!({
            "target": target,
            "keys": self.model.editor_keys(),
            "shown": self.model.editor_drawn(),
            "zen": self.model.editor_zen,
        })
    }
}
