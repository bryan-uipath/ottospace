//! The editor's caret in a file viewer (`editor`): keys, the pointer, ⌘A and ⌘C's text; the
//! view follows the caret a key moves. Its text and its changes: `editing.rs`. Design:
//! `docs/ai/editor/plan.md`.

use super::{Effect, Model, PaneId};
use crate::buffer::Buffer;
use crate::caret::{self, Caret, Pointer};
use crate::features::Feature;
use crate::viewer::{Read, Shows, Viewer};

/// A view the caret goes in: code or text read as lines, not a diff, not markdown drawn.
pub(super) fn takes_caret(view: &Viewer) -> bool {
    !view.diff && matches!(view.shows, Shows::Code | Shows::Text) && matches!(view.read, Read::Shown { .. })
}

impl Model {
    /// Viewer `pane`'s text, as the editor holds it (`editor`).
    pub fn viewer_buffer(&self, pane: PaneId) -> Option<&Buffer> {
        self.doc(pane).map(|doc| &doc.buffer)
    }

    /// What ⌘C copies: the focused viewer's selection, while not empty.
    pub fn viewer_copy(&self) -> Option<(PaneId, &str)> {
        let id = self.keyboard_viewer()?;
        let range = self.viewer(id)?.caret.as_ref()?.selection();
        let text = self.doc(id)?.buffer.text().get(range)?;
        (!text.is_empty()).then_some((id, text))
    }

    /// True if `key` is the caret's in `view`: an arrow's move, ⌘A, Esc over a selection.
    pub(super) fn caret_takes(view: &Viewer, key: &str) -> bool {
        view.caret.as_ref().is_some_and(|c| {
            caret::key_move(key).is_some() || key == "cmd-a" || (key == "escape" && c.anchor != c.head)
        })
    }

    /// The caret's key in viewer `id`, if it is one: moved, and the view follows it.
    pub(super) fn caret_key(&mut self, id: PaneId, key: &str, effects: &mut Vec<Effect>) -> bool {
        let Some((view, doc)) = self.view_doc(id) else { return false };
        doc.after = None;
        let buffer = &doc.buffer;
        if !Self::caret_takes(view, key) {
            return false;
        }
        let Some(was) = view.caret.clone() else { return false };
        let now = match caret::key_move(key) {
            Some((to, extend)) => was.moved(buffer, to, extend),
            None if key == "cmd-a" => Caret::all(buffer),
            // Esc: the selection collapses to the caret.
            None => Caret::at(was.head),
        };
        let line = buffer.line_of(now.head) as u32;
        // A count typed before it is dropped, as another key would.
        (view.caret, view.pending) = (Some(now), Default::default());
        // The caret's line on show.
        if let Some(top) = view.follow(line) {
            effects.push(Effect::ViewerScroll { pane: id, top });
        }
        true
    }

    /// The pointer over viewer `pane`'s `line` at byte `column` of it.
    pub(super) fn viewer_point(&mut self, pane: PaneId, line: u32, column: u32, pointer: Pointer) {
        let Some((view, doc)) = self.view_doc(pane) else { return };
        doc.after = None;
        let (Some(was), buffer) = (&view.caret, &doc.buffer) else { return };
        // Past the line's end: its end; past the last line: the last.
        let line = (line as usize).min(buffer.lines() - 1);
        let at = buffer.line_start(line) + (column as usize).min(buffer.line(line).len());
        view.caret = Some(match pointer {
            Pointer::Down { clicks, shift } => was.click(buffer, at, clicks, shift),
            Pointer::Drag => was.dragged(buffer, at),
            Pointer::Up => was.released(),
        });
    }

    /// After every step: a caret only for a view that takes one, while `editor` is on; a file's
    /// text only while a caret is in it, or unsaved while a view of it takes one. Each pane on a
    /// file shows its dirty dot and its conflict.
    pub(super) fn settle_carets(&mut self) {
        let on = self.features.on(Feature::Editor);
        let buffers = &self.buffers;
        for view in self.viewers.values_mut() {
            if on && takes_caret(view) && view.file.as_ref().is_some_and(|file| buffers.contains_key(file)) {
                view.caret.get_or_insert_default();
            } else {
                view.caret = None;
            }
        }
        // Unsaved text outlives `editor` turned off: back, with a caret, when it is on again.
        let viewers = &self.viewers;
        self.buffers.retain(|file, doc| {
            let keeps = |view: &Viewer| view.caret.is_some() || (doc.unsaved() && takes_caret(view));
            viewers.values().any(|view| view.file.as_ref() == Some(file) && keeps(view))
        });
        for view in self.viewers.values_mut() {
            let doc = view.file.as_ref().and_then(|file| self.buffers.get(file));
            if doc.is_none() {
                view.file = None;
            }
            view.dirty = doc.is_some_and(|doc| doc.buffer.dirty());
            view.conflict = doc.and_then(|doc| doc.conflict);
        }
    }

    /// `editor` turned on: each view that takes a caret is read again, for its text.
    pub(super) fn editor_on(&mut self, effects: &mut Vec<Effect>) {
        let read: Vec<PaneId> = (self.viewers.iter())
            .filter(|(id, view)| takes_caret(view) && self.doc(**id).is_none())
            .map(|(id, _)| *id)
            .collect();
        effects.extend(read.into_iter().map(|pane| Effect::ViewFile { pane }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::Features;
    use crate::layout::Axis;
    use crate::model::{Action, Origin};
    use std::sync::Arc;

    const PATH: &str = "/w/app/src/main.rs";
    const TEXT: &str = "fn main() {\n    let x = 1;\n}\n";

    fn opened(lines: u32) -> (Model, PaneId) {
        let mut m = Model::default();
        m.update(Action::OpenFile {
            path: PATH.into(),
            axis: Axis::Right,
            beside: None,
            reuse: false,
            at: None,
            owner: None,
            tab: false,
        });
        let id = m.focused.unwrap_or_default();
        m.update(
            Action::ViewerRead { pane: id, path: PATH.into(), read: Read::Shown { lines } }.sent_by(Origin::System),
        );
        (m, id)
    }

    fn text(m: &mut Model, id: PaneId, text: &str) {
        m.update(
            Action::ViewerText { pane: id, path: PATH.into(), file: PATH.into(), text: Arc::from(text), stamp: None }
                .sent_by(Origin::System),
        );
    }

    fn at(m: &Model, id: PaneId) -> Option<(usize, usize)> {
        m.viewer(id)?.caret.as_ref().map(|c| (c.anchor, c.head))
    }

    fn keys(m: &mut Model, keys: &[&str]) -> Vec<Effect> {
        keys.iter().flat_map(|key| m.update(Action::ViewerKey { key: key.to_string() })).collect()
    }

    #[test]
    fn the_read_text_gives_a_caret_and_keys_move_it_and_select() {
        let (mut m, id) = opened(3);
        assert_eq!(at(&m, id), None, "no text yet");
        text(&mut m, id, TEXT);
        assert_eq!(at(&m, id), Some((0, 0)));
        assert!(m.viewer_takes("shift-right") && m.viewer_takes("cmd-a") && !m.viewer_takes("escape"));
        keys(&mut m, &["alt-right", "shift-alt-right"]);
        assert_eq!(at(&m, id), Some((2, 7)));
        assert_eq!(m.viewer_copy(), Some((id, " main")));
        // Esc collapses it; ⌃D still scrolls, the caret stays; `j` is a letter, typed.
        assert!(m.viewer_takes("escape") && !m.viewer_takes("j"));
        keys(&mut m, &["escape", "ctrl-d"]);
        assert_eq!((at(&m, id), m.viewer(id).map(|v| v.top)), (Some((7, 7)), Some(1)));
        keys(&mut m, &["cmd-a"]);
        assert_eq!((at(&m, id), m.viewer_copy()), (Some((0, TEXT.len())), Some((id, TEXT))));
        // Only text and code, never a diff or markdown drawn; a client may not hand the text.
        let refused =
            Action::ViewerText { pane: id, path: PATH.into(), file: PATH.into(), text: Arc::from(""), stamp: None };
        assert_eq!(m.refusal(&refused, Origin::Socket), Some(super::super::viewer::SHELLS_ALONE));
    }

    #[test]
    fn the_view_follows_the_caret_a_key_moves() {
        let long: String = (0..100).map(|n| format!("line {n}\n")).collect();
        let (mut m, id) = opened(100);
        text(&mut m, id, &long);
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 80, page: 20 }.sent_by(Origin::System));
        assert_eq!(keys(&mut m, &["down"; 19]), vec![], "line 19 is on show");
        assert_eq!(keys(&mut m, &["down"]), vec![Effect::ViewerScroll { pane: id, top: 1 }]);
        assert_eq!(keys(&mut m, &["cmd-down"]), vec![Effect::ViewerScroll { pane: id, top: 80 }]);
        assert_eq!(keys(&mut m, &["cmd-shift-up"]), vec![Effect::ViewerScroll { pane: id, top: 0 }]);
        assert_eq!(at(&m, id), Some((long.len(), 0)));
        // Letters and digits are typed, not counts or moves.
        keys(&mut m, &["5", "left", "j"]);
        assert_eq!(m.viewer(id).map(|v| v.top), Some(0));
    }

    #[test]
    fn the_pointer_places_selects_and_drags() {
        let (mut m, id) = opened(3);
        text(&mut m, id, TEXT);
        let point = |m: &mut Model, line, column, pointer| {
            m.update(Action::ViewerPoint { pane: id, line, column, pointer });
        };
        point(&mut m, 1, 6, Pointer::Down { clicks: 1, shift: false });
        point(&mut m, 2, 1, Pointer::Drag);
        assert_eq!(at(&m, id), Some((18, 28)));
        point(&mut m, 2, 1, Pointer::Up);
        // Past the line's end: its end; past the last line: the last.
        point(&mut m, 0, 99, Pointer::Down { clicks: 1, shift: true });
        assert_eq!(at(&m, id), Some((18, 11)));
        point(&mut m, 9, 0, Pointer::Down { clicks: 1, shift: false });
        assert_eq!(at(&m, id), Some((TEXT.len(), TEXT.len())));
        point(&mut m, 0, 4, Pointer::Down { clicks: 2, shift: false });
        assert_eq!(m.viewer_copy(), Some((id, "main")));
    }

    #[test]
    fn a_reload_keeps_the_caret_within_and_the_flag_off_takes_it_away() {
        let (mut m, id) = opened(3);
        text(&mut m, id, TEXT);
        keys(&mut m, &["cmd-a"]);
        text(&mut m, id, "fn x");
        assert_eq!(at(&m, id), Some((0, 4)), "cut to the shorter text");
        // Missing now: no caret, no text kept.
        m.update(Action::ViewerRead { pane: id, path: PATH.into(), read: Read::Missing }.sent_by(Origin::System));
        assert_eq!((at(&m, id), m.viewer_buffer(id).is_some()), (None, false));
        m.update(
            Action::ViewerRead { pane: id, path: PATH.into(), read: Read::Shown { lines: 3 } }.sent_by(Origin::System),
        );
        text(&mut m, id, TEXT);
        // Off: no caret, its keys are no viewer's; on again, the file is read again for its text.
        let off = Features::all().with(Feature::Editor, false);
        m.update(Action::SetFeatures { features: off.clone() }.sent_by(Origin::System));
        assert_eq!((at(&m, id), m.viewer_buffer(id).is_some(), m.viewer_takes("shift-left")), (None, false, false));
        text(&mut m, id, TEXT);
        assert_eq!(at(&m, id), None, "of a flag that is off");
        let on = m.update(Action::SetFeatures { features: Features::all() }.sent_by(Origin::System));
        assert!(on.contains(&Effect::ViewFile { pane: id }), "{on:?}");
        // A diff view takes none.
        m.update(Action::OpenDiff { path: PATH.into(), beside: None });
        let diff = m.focused.unwrap_or_default();
        m.update(
            Action::ViewerRead { pane: diff, path: PATH.into(), read: Read::Shown { lines: 3 } }
                .sent_by(Origin::System),
        );
        text(&mut m, diff, TEXT);
        assert_eq!(at(&m, diff), None);
    }
}
