//! Shell half of ⌃G: the editor on a draft (`model::editor`), a file viewer's with no pane, drawn
//! in the drawer where the conversation was, or over the new-task box.

use gpui::{AnyElement, Context, MouseButton, MouseDownEvent, Window, div, prelude::*};
use ottospace_core::model::editor::{DRAFT, Target};
use ottospace_core::{Action, theme};

use crate::look::rgb;
use crate::{Workspace, ui};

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
    /// The drawer's body while the editor is open: what it edits and its Back, its text (a click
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
        let note = div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .text_xs()
            .text_color(rgb(theme::MUTED))
            .child(div().flex_1().min_w_0().truncate().child(format!("{what} · not sent")))
            .child(done);
        // A request of the conversation edited: said, answered in the conversation once the editor closes.
        let waits = chat.and_then(|chat| self.model.waiting_agents(&chat.subject)).map(|who| {
            div()
                .relative()
                .flex_none()
                .px_3()
                .py_1()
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
            .child(self.viewer_body(DRAFT, "", cx))
            .child(self.controls.mark("talk:editor-text".to_string()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    this.editor_click(window, cx);
                    cx.stop_propagation();
                }),
            );
        div().flex_1().min_h_0().flex().flex_col().child(note).child(text).children(waits).into_any_element()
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
        })
    }
}
