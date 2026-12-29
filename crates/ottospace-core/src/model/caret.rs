//! The editor's caret in a file viewer: keys, the pointer, ⌘A and ⌘C's text; the
//! view follows the caret a key moves. Its text and its changes: `editing.rs`. Design:
//! `docs/ai/editor/plan.md`.

use super::{Effect, Model, PaneId};
use crate::buffer::Buffer;
use crate::caret::{self, Caret, Pointer};
use crate::viewer::{Read, Shows, Viewer};
use std::borrow::Cow;

/// A view the caret goes in: code or text read as lines, a diff's rows, not markdown drawn.
pub(super) fn takes_caret(view: &Viewer) -> bool {
    view.diff && matches!(view.read, Read::Diff { rows, .. } if rows > 0)
        || !view.diff && matches!(view.shows, Shows::Code | Shows::Text) && matches!(view.read, Read::Shown { .. })
}

/// A view typed into in place: one that takes the caret, or is being read to.
pub(super) fn typed_in_place(view: &Viewer) -> bool {
    !view.diff && (takes_caret(view) || (matches!(view.shows, Shows::Code | Shows::Text) && view.read == Read::Reading))
}

impl Model {
    /// Viewer `pane`'s text, as the editor holds it.
    pub fn viewer_buffer(&self, pane: PaneId) -> Option<&Buffer> {
        self.doc(pane).map(|doc| &doc.buffer)
    }

    /// The most columns in a row of viewer `pane`'s, `u32::MAX` as many as fit; `None`: its lines do not
    /// wrap. A message's always do.
    pub fn viewer_columns(&self, pane: PaneId) -> Option<u32> {
        let edge = Some(u32::MAX);
        match self.wrap_turned {
            _ if pane == super::editor::DRAFT => edge,
            _ if pane == super::rail_review::RAIL => None,
            Some(false) => None,
            // On, though the setting is off: at the edge.
            Some(true) => self.wrap.columns().or(edge),
            None => self.wrap.columns(),
        }
    }

    /// The line viewer `pane`'s numbers count from (`editor.relative_numbers`): its caret's, from 0.
    pub fn viewer_counts_from(&self, pane: PaneId) -> Option<usize> {
        let caret = self.viewer(pane).filter(|_| self.relative_numbers)?.caret.as_ref()?;
        Some(self.viewer_buffer(pane)?.line_of(caret.head))
    }

    /// What ⌘C copies: the focused viewer's selection, while not empty.
    /// Of several cursors', a line each.
    pub fn viewer_copy(&self) -> Option<(PaneId, Cow<'_, str>)> {
        let id = self.keyboard_viewer()?;
        let buffer = &self.doc(id)?.buffer;
        let lines = self.viewer_mode(id) == Some(crate::vim_edit::Mode::VisualLine);
        let mut ranges: Vec<_> = (self.viewer_others(id).into_iter())
            .map(|(caret, visual)| visual.map_or_else(|| caret.selection(), |(range, _)| range))
            .chain([self.viewer_selection(id)?])
            .filter(|range| !range.is_empty())
            .collect();
        ranges.sort_by_key(|range| range.start);
        if let [range] = &ranges[..] {
            return Some((id, buffer.text().get(range.clone())?.into()));
        }
        let took = |range: std::ops::Range<usize>| {
            // Lines whole have their breaks.
            let lines = lines || buffer.text()[range.clone()].ends_with('\n');
            crate::vim_op::taken(buffer, &crate::vim_op::Region { range, lines })
        };
        let took: Vec<_> = ranges.into_iter().map(took).collect();
        Some((id, super::cursors::joined(&took).text.into())).filter(|(_, text): &(_, Cow<str>)| !text.is_empty())
    }

    /// The comment foot shows in viewer `id`: a selection or a comment where its keys work (not
    /// rendered markdown). A comment is typed in its inset; a thread in focus says its own keys.
    pub fn comment_foot_shows(&self, id: PaneId) -> bool {
        let typing = matches!(&self.mark_input, Some(crate::marks::MarkInput::Comment { pane, .. }) if *pane == id);
        let review = !self.posting.is_empty() || !self.review_drafts().is_empty();
        let tray = review || !self.space_comments().is_empty() || self.space_discarded().is_some();
        // A message takes no comment.
        !typing
            && id != super::editor::DRAFT
            && self
                .viewer(id)
                .is_some_and(|view| view.selectable() && ((view.select.is_some() && view.thread.is_none()) || tray))
    }

    /// A foot (a comment's, a conflict's, a waiting program's) covers the last rows of viewer `id`.
    pub fn viewer_foot(&self, id: PaneId) -> bool {
        self.comment_foot_shows(id)
            || self.program_edit(id).is_some()
            || self.viewer(id).is_some_and(|view| view.conflict.is_some())
    }

    /// The rows a move of the caret keeps from viewer `id`'s top and bottom edges: not under a
    /// fade, nor a foot.
    pub(super) fn viewer_clear(&self, id: PaneId) -> [u32; 2] {
        [1, if self.viewer_foot(id) { crate::viewer::FOOT_ROWS } else { 1 }]
    }

    /// True if `key` is the caret's in `view`: an arrow's move, ⌘A, Esc over a selection.
    pub(super) fn caret_takes(view: &Viewer, key: &str) -> bool {
        view.caret.as_ref().is_some_and(|c| {
            caret::key_move(key).is_some()
                || key == "cmd-a"
                || (key == "escape" && (c.anchor != c.head || !view.cursors.is_empty()))
        })
    }

    /// The caret's key in viewer `id`, if it is one: at each cursor; ⌥⇧↓ ⌥⇧↑ make one more, Esc
    /// leaves one.
    pub(super) fn caret_key(&mut self, id: PaneId, key: &str, effects: &mut Vec<Effect>) -> bool {
        let Some(view) = self.viewers.get_mut(&id).filter(|view| Self::caret_takes(view, key)) else { return false };
        if let Some(below) = super::cursors::adds(key) {
            // One caret in a diff.
            if view.diff {
                return true;
            }
            self.cursor_beside(id, below, effects);
        } else if key == "escape" && !view.cursors.is_empty() {
            view.cursors.others.clear();
            self.caret_key_one(id, key, effects);
        } else {
            self.at_each(id, effects, |m, _, effects| m.caret_key_one(id, key, effects));
        }
        true
    }

    fn caret_key_one(&mut self, id: PaneId, key: &str, effects: &mut Vec<Effect>) {
        let clear = self.viewer_clear(id);
        let Some((view, doc)) = self.view_doc(id) else { return };
        doc.after = None;
        let buffer = &doc.buffer;
        let Some(was) = view.caret.clone() else { return };
        if let Some(vim) = view.vim.as_mut() {
            vim.clear();
        }
        let visual = view.vim.as_ref().is_some_and(|vim| vim.mode.visual());
        let mut now = match caret::key_move(key) {
            // In Visual every move grows the selection.
            // A wrapped line's rows are gone through one by one.
            Some((to @ (caret::Move::Up | caret::Move::Down), extend))
                if let Some((head, goal)) = view.wraps.stepped(
                    buffer,
                    was.head,
                    was.goal,
                    if to == caret::Move::Down { 1 } else { -1 },
                    buffer.lines() - 1,
                ) =>
            {
                Caret::span(if extend || visual { was.anchor } else { head }, head, Some(goal))
            }
            Some((to, extend)) => was.moved(buffer, to, extend || visual),
            None if key == "cmd-a" => Caret::all(buffer),
            // Esc: the selection collapses to the caret.
            None => Caret::at(was.head),
        };
        // A block is no more: every line.
        if let Some(vim) = view.vim.as_mut().filter(|vim| vim.mode == crate::vim_edit::Mode::VisualBlock)
            && key == "cmd-a"
        {
            vim.mode = crate::vim_edit::Mode::VisualLine;
        }
        // ⇧→ from Normal: Visual, as many characters (⇧→ on `f`: `f` alone); ⌘A: every line.
        if let Some(vim) = view.vim.as_mut().filter(|vim| vim.mode == crate::vim_edit::Mode::Normal)
            && now.anchor != now.head
        {
            now = crate::vim_edit::inclusive(buffer, &now);
            vim.mode = if key == "cmd-a" { crate::vim_edit::Mode::VisualLine } else { crate::vim_edit::Mode::Visual };
        }
        // A count typed before it is dropped, as another key would.
        (view.caret, view.pending) = (Some(now), Default::default());
        // The caret's line on show.
        if let Some(top) = view.follow_caret(buffer, clear) {
            effects.push(Effect::ViewerScroll { pane: id, top });
        }
    }

    /// The pointer over viewer `pane`'s `line` at byte `column` of it.
    pub(super) fn viewer_point(
        &mut self,
        pane: PaneId,
        line: u32,
        column: u32,
        pointer: Pointer,
        effects: &mut Vec<Effect>,
    ) {
        // One caret in a diff.
        if matches!(pointer, Pointer::Another | Pointer::Column) && self.viewer(pane).is_some_and(|view| view.diff) {
            return;
        }
        // ⇧-click, and a drag from it: a block's corner.
        if matches!(pointer, Pointer::Down { shift: true, .. } | Pointer::Drag | Pointer::Up)
            && let Some(was) = self.block_alone(pane)
        {
            self.viewer_point(pane, line, column, pointer, effects);
            return self.block_spread(pane, Some(was), false, effects);
        }
        let Some((view, doc)) = self.view_doc(pane) else { return };
        doc.after = None;
        let (Some(was), buffer) = (&view.caret, &doc.buffer) else { return };
        // A click leaves a diff's thread in focus.
        if view.diff && matches!(pointer, Pointer::Down { .. }) && view.thread.take().is_some() {
            view.select = None;
        }
        // An operator waiting takes no selection made meanwhile (`d`, a double click, `d`).
        if let Some(vim) = view.vim.as_mut() {
            vim.clear();
        }
        // A click ends Visual mode; a drag from it selects again (`settle_vim`).
        if let (Pointer::Down { shift: false, .. }, Some(vim)) = (pointer, view.vim.as_mut())
            && vim.mode.visual()
        {
            vim.mode = crate::vim_edit::Mode::Normal;
        }
        // Past the line's end: its end; past the last line: the last.
        let line = (line as usize).min(buffer.lines() - 1);
        let at = buffer.line_start(line) + (column as usize).min(buffer.line(line).len());
        if matches!(pointer, Pointer::Down { shift: false, .. }) {
            view.cursors.others.clear();
        }
        // Past the line's end, as many columns past it.
        let past = (column as usize).saturating_sub(buffer.line(line).len());
        let on = || [line, caret::column(buffer, buffer.snap(at)) + past];
        let mut now = match pointer {
            Pointer::Down { clicks, shift } => was.click(buffer, at, clicks, shift),
            Pointer::Drag => was.dragged(buffer, at),
            Pointer::Up => was.released(),
            Pointer::Another => {
                (view.cursors.pressed, view.cursors.dragged) = (Some(on()), false);
                return self.cursor_turn(pane, at);
            }
            Pointer::Column => {
                let on = on();
                return self.cursor_column(pane, on, effects);
            }
        };
        // Out of Insert a new selection (a drag, a double click) is Visual's, as many characters.
        let fresh = matches!(pointer, Pointer::Drag | Pointer::Down { shift: false, .. });
        if let Some(vim) = view.vim.as_mut().filter(|vim| !vim.mode.types())
            && fresh
            && now.anchor != now.head
        {
            now = crate::vim_edit::inclusive(buffer, &now);
            vim.mode = crate::vim_edit::Mode::Visual;
        }
        view.caret = Some(now);
    }

    /// After every step: a caret only for a view that takes one; a file's
    /// text only while a caret is in it, or its Preview shows. Each pane on a
    /// file shows its dirty dot and its conflict.
    pub(super) fn settle_carets(&mut self) {
        let buffers = &self.buffers;
        for view in self.viewers.values_mut() {
            // A diff's rows read again are others until their text comes.
            let text = view.file.as_ref().and_then(|file| buffers.get(file));
            let fits = text.is_some_and(|doc| !view.diff || doc.buffer.lines() == view.rows() as usize);
            if takes_caret(view) && fits {
                view.caret.get_or_insert_default();
            } else if view.drawn() && text.is_some() {
                // Its Preview: what was typed, and its undo, wait for Edit.
                view.caret = None;
                view.cursors.others.clear();
            } else {
                // Nor is it on the text another pane still types in (seed 79656).
                (view.caret, view.file) = (None, None);
                view.cursors.others.clear();
            }
        }
        let viewers = &self.viewers;
        self.buffers.retain(|file, doc| {
            doc.owed()
                || viewers
                    .values()
                    .any(|view| view.file.as_ref() == Some(file) && (view.caret.is_some() || view.drawn()))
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
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(m.viewer_copy(), Some((id, " main".into())));
        // Esc collapses it; ⌃D scrolls, the caret with it at its column; `j` is a letter, typed.
        assert!(m.viewer_takes("escape") && !m.viewer_takes("j"));
        keys(&mut m, &["escape", "ctrl-d"]);
        assert_eq!((at(&m, id), m.viewer(id).map(|v| v.top)), (Some((19, 19)), Some(1)));
        keys(&mut m, &["cmd-a"]);
        assert_eq!((at(&m, id), m.viewer_copy()), (Some((0, TEXT.len())), Some((id, TEXT.into()))));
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
        assert_eq!(keys(&mut m, &["down"; 18]), vec![], "line 18, a row in from the edge");
        // One row a key from there, and back up.
        let to = |top| Effect::ViewerScroll { pane: id, top };
        assert_eq!(keys(&mut m, &["down"; 3]), vec![to(1), to(2), to(3)]);
        assert_eq!(keys(&mut m, &["up"; 18]), vec![to(2)], "line 3, a row in from the top");
        // With a comment's foot over the last rows, clear of it.
        keys(&mut m, &["cmd-up"]);
        m.update(Action::ViewerComment { pane: id, line: 0 });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("why".into()) });
        m.update(Action::MarkSubmit);
        assert_eq!(keys(&mut m, &["down"; 16]), vec![], "line 16, over the foot's three rows");
        assert_eq!(keys(&mut m, &["down"]), vec![to(1)]);
        assert_eq!(keys(&mut m, &["cmd-down"]), vec![to(80)]);
        assert_eq!(keys(&mut m, &["cmd-shift-up"]), vec![Effect::ViewerScroll { pane: id, top: 0 }]);
        assert_eq!(at(&m, id), Some((long.len(), 0)));
        // Letters and digits are typed, not counts or moves.
        keys(&mut m, &["5", "left", "j"]);
        assert_eq!(m.viewer(id).map(|v| v.top), Some(0));
    }

    /// Insets between the lines: every move and page still ends with the caret's line on show.
    #[test]
    fn the_caret_stays_on_show_past_insets() {
        let long: String = (0..200).map(|n| format!("line {n}\n")).collect();
        let (mut m, id) = opened(200);
        text(&mut m, id, &long);
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 181, page: 20 }.sent_by(Origin::System));
        let insets = [3, 18, 19, 60, 199].map(|after| crate::insets::Inset { id: after, after, rows: 4 }).to_vec();
        m.update(Action::ViewerInsets { pane: id, insets }.sent_by(Origin::System));
        for key in ["pagedown", "pageup", "pagedown", "pagedown", "ctrl-d", "ctrl-u", "cmd-down", "up", "cmd-up"]
            .into_iter()
            .chain(["down"; 30])
            .chain(["up"; 25])
        {
            keys(&mut m, &[key]);
            let (view, buffer) = (m.viewer(id).unwrap(), m.viewer_buffer(id).unwrap());
            let line = buffer.line_of(view.caret.as_ref().unwrap().head) as u32;
            let at = view.insets.shown(line);
            assert!(view.top <= at && at < view.top + view.page, "after {key}: row {at}, top {}", view.top);
        }
    }

    /// A comment taller than the view: pages go through its words and out both ends, one page a key.
    #[test]
    fn pages_go_through_an_inset_taller_than_the_view() {
        let long: String = (0..100).map(|n| format!("line {n}\n")).collect();
        let (mut m, id) = opened(100);
        text(&mut m, id, &long);
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 81, page: 20 }.sent_by(Origin::System));
        let insets = vec![crate::insets::Inset { id: 1, after: 10, rows: 60 }];
        m.update(Action::ViewerInsets { pane: id, insets }.sent_by(Origin::System));
        keys(&mut m, &["down"; 10]);
        for (key, step) in [("pagedown", 20), ("ctrl-d", 10)] {
            let mut top = m.viewer(id).unwrap().top;
            while top < 71 {
                keys(&mut m, &[key]);
                assert_eq!(m.viewer(id).unwrap().top, top + step, "{key}");
                top += step;
            }
            let caret = m.viewer(id).unwrap().caret.as_ref().unwrap().head;
            assert!(m.viewer_buffer(id).unwrap().line_of(caret) > 10, "{key}: past it");
            while top > 0 {
                keys(&mut m, &["pageup"]);
                assert_eq!(m.viewer(id).unwrap().top, top.saturating_sub(20));
                top = top.saturating_sub(20);
            }
        }
    }

    /// Every key that moves the caret or the view ends with the caret's line on show: a page down
    /// takes the caret a page too (its column kept), the file's ends land whole.
    #[test]
    fn the_caret_stays_on_show_after_pages_and_jumps() {
        let long: String = (0..1000).map(|n| format!("line {n}\n")).collect();
        let (mut m, id) = opened(1001);
        text(&mut m, id, &long);
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 961, page: 40 }.sent_by(Origin::System));
        let shown = |m: &Model| {
            let (view, buffer) = (m.viewer(id).unwrap(), m.viewer_buffer(id).unwrap());
            let line = buffer.line_of(view.caret.as_ref().unwrap().head) as u32;
            (view.top <= line && line < view.top + view.page, line, view.top)
        };
        keys(&mut m, &["down", "down", "right", "right"]);
        for key in ["pagedown", "pagedown", "ctrl-d", "ctrl-u", "pageup", "cmd-down", "up", "up", "cmd-up", "pagedown"]
        {
            keys(&mut m, &[key]);
            assert!(shown(&m).0, "after {key}: {:?}", shown(&m));
        }
        // Two pages and a half down, two back: the caret moved with them, at its column.
        keys(&mut m, &["cmd-up", "down", "down", "right", "right", "pagedown"]);
        assert_eq!((shown(&m).1, m.viewer(id).map(|v| v.top)), (42, Some(40)));
        let head = m.viewer(id).and_then(|v| v.caret.as_ref()).map(|c| c.head);
        assert_eq!(head, Some(long.find("line 42").unwrap() + 2), "its column kept");
        // At the end: the last line whole on the last page.
        keys(&mut m, &["cmd-down"]);
        assert_eq!(shown(&m), (true, 1000, 961));
    }

    #[test]
    fn follow_handles_last_rows() {
        let page = 40;
        for n in [0u32, 1, 39, 40, 41, 6000] {
            for newline in [false, true] {
                let mut body: String = (0..n).map(|k| format!("l{k}\n")).collect();
                if !newline {
                    body.pop();
                }
                let (mut m, id) = opened(n + 1);
                text(&mut m, id, &body);
                // As the shell lays it out: two spare rows under the last.
                let lines = m.viewer_buffer(id).unwrap().lines() as u32;
                let most = (lines + 2).saturating_sub(page);
                m.update(Action::ViewerScrolled { pane: id, top: 0, most, page }.sent_by(Origin::System));
                for key in
                    ["cmd-down", "cmd-up", "pagedown", "pagedown", "pagedown", "pageup", "cmd-down", "pageup", "up"]
                {
                    keys(&mut m, &[key]);
                    let (view, buffer) = (m.viewer(id).unwrap(), m.viewer_buffer(id).unwrap());
                    let line = buffer.line_of(view.caret.as_ref().unwrap().head) as u32;
                    assert!(
                        view.top <= line && line < view.top + page,
                        "{n} lines ({newline}), {key}: {line} {}",
                        view.top
                    );
                }
                keys(&mut m, &["cmd-down"]);
                let head = m.viewer(id).and_then(|v| v.caret.as_ref()).map(|c| c.head);
                assert_eq!(head, Some(body.len()), "{n} lines: the end, past its trailing empty row too");
                // Its view at its end: the room under the last line shows.
                assert_eq!(m.viewer(id).map(|v| v.top), Some(most), "{n} lines ({newline})");
            }
        }
    }

    /// Seeded files, views and keys: after every key that moves the caret or the view, the caret's
    /// line is on show (the view told its rows as the shell lays them out, after each key).
    #[test]
    fn follow_contains_head() {
        const KEYS: &[&str] = &[
            "up",
            "down",
            "left",
            "right",
            "pageup",
            "pagedown",
            "ctrl-d",
            "ctrl-u",
            "cmd-up",
            "cmd-down",
            "alt-left",
            "alt-right",
            "shift-down",
            "cmd-shift-down",
            "cmd-shift-up",
            "enter",
            "backspace",
            "cmd-z",
        ];
        let mut rng = crate::fuzz::Rng::new(0x2545_f491_4f6c_dd1d);
        let mut below = |n: usize| rng.below(n);
        for seed in 0..150 {
            let lines = 1 + below(300);
            let body: String = (0..lines).map(|n| format!("{}{}\n", "é".repeat(below(30)), n)).collect();
            let (mut m, id) = opened(lines as u32);
            text(&mut m, id, &body);
            let page = 1 + below(60) as u32;
            let tell = |m: &mut Model, top: u32| {
                let rows = m.viewer_buffer(id).map_or(0, |b| b.lines()) as u32;
                let most = (rows + 2).saturating_sub(page);
                m.update(Action::ViewerScrolled { pane: id, top: top.min(most), most, page }.sent_by(Origin::System));
            };
            let top = below(lines) as u32;
            tell(&mut m, top);
            for _ in 0..60 {
                let key = KEYS[below(KEYS.len())];
                let place = |m: &Model| m.viewer(id).map(|v| (v.caret.as_ref().map(|c| c.head), v.top));
                let before = place(&m);
                keys(&mut m, &[key]);
                let top = m.viewer(id).map_or(0, |v| v.top);
                tell(&mut m, top);
                if place(&m) == before {
                    continue;
                }
                let (view, buffer) = (m.viewer(id).unwrap(), m.viewer_buffer(id).unwrap());
                let line = buffer.line_of(view.caret.as_ref().unwrap().head) as u32;
                assert!(
                    view.top <= line && line < view.top + page,
                    "seed {seed}, {key}: line {line}, top {}, page {page}",
                    view.top
                );
            }
        }
    }

    #[test]
    fn paging_onto_the_last_line_shows_the_room_under_it() {
        // 100 lines, 40 on show, two spare rows: the view's end is 62.
        let body: String = (0..100).map(|n| format!("l{n}\n")).collect::<String>().trim_end().to_string();
        let (mut m, id) = opened(100);
        text(&mut m, id, &body);
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 62, page: 40 }.sent_by(Origin::System));
        keys(&mut m, &["cmd-up"]);
        for _ in 0..39 {
            keys(&mut m, &["down"]);
        }
        keys(&mut m, &["pagedown", "ctrl-d"]);
        let view = m.viewer(id).unwrap();
        let line = m.viewer_buffer(id).unwrap().line_of(view.caret.as_ref().unwrap().head);
        assert_eq!((line, view.top), (99, 62));
    }

    #[test]
    fn paging_keeps_grapheme_column() {
        let mut lines = vec!["mid".to_string(); 200];
        (lines[0], lines[40], lines[80]) = ("a👩‍💻é rest".into(), "s".into(), "abcdefgh".into());
        let body = lines.join("\n");
        let (mut m, id) = opened(200);
        text(&mut m, id, &body);
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 162, page: 40 }.sent_by(Origin::System));
        let start = |line: usize| lines[..line].iter().map(|l| l.len() + 1).sum::<usize>();
        let head = |m: &Model| m.viewer(id).and_then(|v| v.caret.as_ref()).map(|c| c.head);
        // After three graphemes, the second of them four chars.
        keys(&mut m, &["right", "right", "right"]);
        assert_eq!(head(&m), Some("a👩‍💻é".len()));
        // A short line clamps it; the next long one has its column back.
        keys(&mut m, &["pagedown"]);
        assert_eq!(head(&m), Some(start(40) + 1));
        keys(&mut m, &["pagedown"]);
        assert_eq!(head(&m), Some(start(80) + 3));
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
        assert_eq!(m.viewer_copy(), Some((id, "main".into())));
    }

    /// Lines of three rows with comments between them: every row move and page ends with the caret on show,
    /// and a page of 20 rows takes it 20, whatever is among them.
    #[test]
    fn the_caret_goes_by_rows_past_wrapped_lines_and_insets() {
        let long = "one two three four\n".repeat(60);
        let (mut m, id) = opened(60);
        text(&mut m, id, &long);
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 41, page: 20 }.sent_by(Origin::System));
        let wrap = |line| crate::wraps::Wrap { line, starts: vec![8, 14], indent: 2 };
        let wraps = (0..60).step_by(2).map(wrap).collect();
        let sent = m.update(Action::ViewerWraps { pane: id, wraps, size: None, edited: false }.sent_by(Origin::System));
        assert_eq!((sent, m.viewer(id).and_then(|v| v.most)), (vec![], Some(41 + 60)));
        let insets = [4, 11].map(|after| crate::insets::Inset { id: after, after, rows: 4 }).to_vec();
        m.update(Action::ViewerInsets { pane: id, insets }.sent_by(Origin::System));
        let row = |m: &Model| {
            let (view, buffer) = (m.viewer(id).unwrap(), m.viewer_buffer(id).unwrap());
            let at = view.caret_row(buffer, view.caret.as_ref().unwrap().head);
            assert!(view.top <= at && at < view.top + view.page, "row {at}, top {}", view.top);
            at
        };
        let steps = ["down"; 40].into_iter().chain(["pageup", "pagedown", "ctrl-d", "ctrl-u"]).chain(["up"; 45]);
        for key in steps {
            let was = row(&m);
            keys(&mut m, &[key]);
            assert!(if key.contains("up") || key == "ctrl-u" { row(&m) <= was } else { row(&m) > was }, "{key}");
        }
        assert_eq!(row(&m), 0);
        // From row 0: 20 is in the first comment's rows or a line's, near enough either way.
        keys(&mut m, &["pagedown"]);
        assert!((16..=24).contains(&row(&m)), "{}", row(&m));
    }

    #[test]
    fn a_wrapped_view_moves_only_for_its_own_keys_and_keeps_its_text() {
        let long = format!("{}\n", "abcdefgh".repeat(10)).repeat(40);
        let (mut m, id) = opened(40);
        text(&mut m, id, &long);
        let wraps = |m: &mut Model, by: usize, edited| {
            let starts: Vec<u32> = (by..80).step_by(by).map(|at| at as u32).collect();
            let wraps = (0..40).map(|line| crate::wraps::Wrap { line, starts: starts.clone(), indent: 0 }).collect();
            m.update(Action::ViewerWraps { pane: id, wraps, size: None, edited }.sent_by(Origin::System))
        };
        let scrolled = |m: &mut Model, top| {
            let most = m.viewer(id).and_then(|v| v.most).unwrap_or(400);
            m.update(Action::ViewerScrolled { pane: id, top, most, page: 20 }.sent_by(Origin::System));
        };
        let top = |m: &Model| m.viewer(id).map(|v| v.top);
        scrolled(&mut m, 0);
        wraps(&mut m, 8, false);
        // ↵ at its first line's start: that line's rows are under the caret, so the view stays.
        assert_eq!((keys(&mut m, &["enter"]), top(&m)), (vec![], Some(0)));
        assert_eq!((wraps(&mut m, 8, true), top(&m)), (vec![], Some(0)));
        // The byte at the top stays there, twice as wide: row 6 of line 5, byte 48, is on row 3.
        scrolled(&mut m, 56);
        wraps(&mut m, 16, false);
        assert_eq!(top(&m), Some(5 * 5 + 3));
        // Its caret on the last row, and typed in elsewhere: no move.
        scrolled(&mut m, 0);
        keys(&mut m, &["cmd-up"]);
        (0..17).for_each(|_| drop(keys(&mut m, &["down"])));
        let was = top(&m);
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: crate::Kind::Terminal });
        assert_eq!(m.keyboard_viewer(), None);
        assert_eq!((wraps(&mut m, 8, true), top(&m).map(|top| top / 10)), (vec![], was.map(|top| top / 10)));
    }

    #[test]
    fn pages_go_through_a_comment_taller_than_the_view() {
        let (mut m, id) = opened(60);
        text(&mut m, id, &"one two three\n".repeat(60));
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 40, page: 20 }.sent_by(Origin::System));
        let wraps = vec![crate::wraps::Wrap { line: 50, starts: vec![4], indent: 0 }];
        m.update(Action::ViewerWraps { pane: id, wraps, size: None, edited: false }.sent_by(Origin::System));
        let insets = vec![crate::insets::Inset { id: 1, after: 19, rows: 60 }];
        m.update(Action::ViewerInsets { pane: id, insets }.sent_by(Origin::System));
        let mut last = 0;
        for _ in 0..4 {
            keys(&mut m, &["pagedown"]);
            let top = m.viewer(id).unwrap().top;
            assert!(top > last, "stuck at {top}");
            last = top;
        }
    }

    #[test]
    fn lines_wrap_at_the_edge_at_a_column_or_not_by_the_setting() {
        let (mut m, id) = opened(3);
        assert_eq!(m.viewer_columns(id), Some(u32::MAX));
        for (set, columns) in [("false", None), ("100", Some(100)), ("3", Some(20)), ("true", Some(u32::MAX))] {
            let text = format!(r#"{{"editor": {{"wrap": {set}}}}}"#);
            m.update(Action::SettingsRead { text, written: false }.sent_by(Origin::System));
            assert_eq!(m.viewer_columns(id), columns, "{set}");
            assert_eq!(m.viewer_columns(crate::model::editor::DRAFT), Some(u32::MAX), "a message always");
        }
    }

    #[test]
    fn relative_numbers_count_from_the_carets_line_by_the_setting() {
        let (mut m, id) = opened(3);
        text(&mut m, id, TEXT);
        keys(&mut m, &["down"]);
        assert_eq!(m.viewer_counts_from(id), None);
        let set = |m: &mut Model, text: &str| {
            m.update(Action::SettingsRead { text: text.into(), written: false }.sent_by(Origin::System));
        };
        set(&mut m, r#"{"editor": {"relative_numbers": true}}"#);
        assert_eq!(m.viewer_counts_from(id), Some(1));
        keys(&mut m, &["down"]);
        assert_eq!(m.viewer_counts_from(id), Some(2));
        set(&mut m, "{}");
        assert_eq!(m.viewer_counts_from(id), None);
    }

    #[test]
    fn a_reload_keeps_the_caret_within_and_a_diff_takes_no_files_text() {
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
        // Nor does a diff view take a file's.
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
