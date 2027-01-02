//! The caret in a diff: vim's motions, search and yank over its rows, a text only read. `V` picks
//! rows to comment on (`Viewer::select`), so vim's V-LINE and the picked rows are one. A diff's own
//! keys (`]c`, `za`, `gb`, `c`) come first (`viewer_key`).

use super::editing::Doc;
use super::{Effect, Model, PaneId};
use crate::buffer::Buffer;
use crate::caret::Caret;
use crate::insets::Insets;
use crate::viewer::Viewer;
use crate::vim_edit::{self, Command, Mode, Motion};
use crate::vim_op::Op;

/// What a diff's rows are kept under among the texts: no path, which starts with `/`.
fn rows_of(pane: PaneId) -> String {
    format!("diff:{pane}")
}

/// `command` changes no text.
fn reads(command: &Command) -> bool {
    match command {
        Command::Operate { op, .. } => *op == Op::Yank,
        Command::Visual(mode) => *mode != Mode::VisualBlock,
        Command::Move { .. }
        | Command::Search { .. }
        | Command::Star { .. }
        | Command::Place { .. }
        | Command::Select { .. }
        | Command::OtherEnd
        | Command::Reselect
        | Command::Mark(_)
        | Command::Comment
        | Command::Hover
        | Command::Definition
        | Command::References
        | Command::Jump { .. } => true,
        _ => false,
    }
}

impl Model {
    /// Diff `pane`'s rows, a line each, as the shell read them: the caret on the line it was on, else at
    /// the change the diff opens at.
    pub(super) fn diff_text(&mut self, pane: PaneId, text: &str) {
        let Some(view) = self.viewers.get_mut(&pane).filter(|view| super::caret::takes_caret(view)) else { return };
        // An empty last row as a space: vim goes to no empty line after a final break.
        let text = if text.ends_with('\n') { format!("{text} ") } else { text.to_string() };
        let buffer = Buffer::new(&text);
        if buffer.lines() != view.rows() as usize {
            return;
        }
        let file = rows_of(pane);
        let was = view.caret.as_ref().zip(self.buffers.get(&file));
        let column = was.map(|(caret, doc)| caret.head - doc.buffer.line_start(doc.buffer.line_of(caret.head)));
        // The change gone to may be on other rows now.
        let row = view.change.or(view.on).unwrap_or_else(|| view.here()).min(view.rows() - 1) as usize;
        let head = match column {
            Some(column) => buffer.snap(buffer.line_start(row) + column.min(buffer.line(row).len())),
            None => vim_edit::first_non_blank(&buffer, row),
        };
        // A thread in focus is by its caret's place.
        view.thread = view.thread.map(|(id, _)| (id, head));
        (view.caret, view.file, view.on) = (Some(Caret::at(head)), Some(file.clone()), Some(row as u32));
        let was = self.buffers.insert(file, Doc::new(&text, None));
        // A staged change reads the same, whatever its file says since.
        self.after_stale(pane);
        if was.is_some_and(|was| was.buffer.text() != text) {
            self.hover_leaves(pane);
        }
    }

    /// The lines of the characters picked in diff `id` (vim's Visual).
    pub(super) fn diff_picked(&self, id: PaneId) -> Option<[u32; 2]> {
        let view = self.viewer(id).filter(|view| view.diff)?;
        let (caret, buffer) = (view.caret.as_ref()?, self.viewer_buffer(id)?);
        let picked = [caret.anchor.min(caret.head), caret.anchor.max(caret.head)];
        (self.viewer_mode(id) == Some(Mode::Visual)).then(|| picked.map(|at| buffer.line_of(at) as u32))
    }

    /// Vim's key in diff `id`, once none of the diff's own: what was typed before it (`3`, `g`) first.
    /// False: not vim's.
    pub(super) fn diff_vim_key(&mut self, id: PaneId, key: &str, effects: &mut Vec<Effect>) -> bool {
        let Some(view) = self.viewers.get_mut(&id).filter(|view| view.diff && view.caret.is_some()) else {
            return false;
        };
        if !Self::vim_takes(view, key) {
            return false;
        }
        let waits = view.vim_waits();
        // Kept by the diff until its next key: `gb` is its own, `gg` vim's.
        let digit = key.len() == 1 && key.as_bytes()[0].is_ascii_digit();
        let after_g = view.pending.pending().is_some_and(|typed| typed.ends_with('g'));
        // Pages, and the text's ends: the view's.
        if !waits && matches!(key, "space" | " " | "home" | "end") {
            return false;
        }
        if !waits && !after_g && (key == "g" || digit && (key != "0" || view.pending.pending().is_some())) {
            view.pending.press(key);
            return true;
        }
        let typed = std::mem::take(&mut view.pending).pending().filter(|_| key != "escape").unwrap_or_default();
        let wrapped = !view.wraps.is_empty();
        let Some(vim) = view.vim.as_mut() else { return false };
        for c in typed.chars() {
            vim.press(c.encode_utf8(&mut [0; 4]));
        }
        // Esc with a command waiting drops it; in Visual it ends that.
        if key == "escape" && !waits && vim.mode.visual() {
            self.vim_escape(id);
        } else {
            let command = match (wrapped, key) {
                (true, "up" | "down") => vim.press_row(key),
                _ => vim.press(key),
            };
            // What takes text away or to the clipboard, a comment under their name, and a server asked, is the user's alone.
            let asks = matches!(command, Command::Hover | Command::Definition | Command::References);
            let users = asks || matches!(command, Command::Operate { .. } | Command::Comment);
            if reads(&command) && (self.by_user || !users) {
                self.diff_vim_run(id, command, effects);
            }
        }
        true
    }

    /// `command`, folded rows gone over as the one they show as; gone to by any other way, they open.
    fn diff_vim_run(&mut self, id: PaneId, command: Command, effects: &mut Vec<Effect>) {
        let folds = self.viewer(id).map_or_else(Vec::new, |view| view.insets.folds().to_vec());
        let folds = Insets::default().folding(folds);
        let on = self.viewer(id).and_then(|view| view.on);
        if let (Command::Move { motion, count }, Some(on), false) = (&command, on, folds.folds().is_empty()) {
            let (count, last) = (count.unwrap_or(1), self.viewer(id).map_or(0, Viewer::rows).saturating_sub(1));
            // Picked by the line, the fold that ends the file is picked whole.
            let whole = self.viewer_mode(id) == Some(Mode::VisualLine);
            let ends = |row: u32| whole && folds.fold_of(row).is_some_and(|[_, end]| end == last);
            match motion {
                Motion::Down | Motion::Up => {
                    let down = *motion == Motion::Down;
                    let steps = if down { i64::from(count) } else { -i64::from(count) };
                    let shown = i64::from(folds.shown(on)) + steps;
                    let to = folds.row(shown.clamp(0, i64::from(folds.shown(last))) as u32);
                    let to = if down && ends(to) { last } else { to };
                    // By as many lines as that is, so the column stays the one gone from.
                    if to != on {
                        let motion = if to > on { Motion::Down } else { Motion::Up };
                        self.vim_run(id, Command::Move { motion, count: Some(to.abs_diff(on)) }, effects);
                    }
                    return;
                }
                Motion::RowDown | Motion::RowUp => {
                    let down = *motion == Motion::RowDown;
                    let clear = self.viewer_clear(id);
                    let Some((view, doc)) = self.view_doc(id) else { return };
                    let (Some(caret), buffer) = (view.caret.clone(), &doc.buffer) else { return };
                    let goal = view.wraps.column(buffer, caret.head, caret.goal);
                    let line = |head: usize| buffer.line_of(head) as u32;
                    let mut head = caret.head;
                    for _ in 0..count {
                        // Out of a fold from its far end, into one at its first row.
                        let from = match folds.fold_of(line(head)) {
                            Some([_, end]) if down => crate::vim_op::line_end(buffer, end as usize),
                            Some([first, _]) => buffer.line_start(first as usize),
                            None => head,
                        };
                        let by = if down { 1 } else { -1 };
                        let Some((to, _)) = view.wraps.stepped(buffer, from, Some(goal), by, last as usize) else {
                            break;
                        };
                        head = match folds.fold_of(line(to)) {
                            Some([first, _]) if first != line(to) => {
                                view.wraps.at_column(buffer, first as usize, 0, goal)
                            }
                            _ => to,
                        };
                    }
                    if down && ends(line(head)) {
                        head = buffer.line_start(last as usize);
                    }
                    let head = vim_edit::normal_at(buffer, head);
                    let visual = view.vim.as_ref().is_some_and(|vim| vim.mode.visual());
                    view.caret = Some(Caret::span(if visual { caret.anchor } else { head }, head, Some(goal)));
                    if let Some(top) = view.follow_caret(buffer, clear) {
                        effects.push(Effect::ViewerScroll { pane: id, top });
                    }
                    return;
                }
                _ => {}
            }
        }
        self.vim_run(id, command, effects);
        let Some((view, doc)) = self.view_doc(id) else { return };
        let Some(row) = view.caret.as_ref().map(|caret| doc.buffer.line_of(caret.head) as u32) else { return };
        if Some(row) != on && folds.fold_of(row).is_some_and(|[first, _]| first != row) {
            self.diff_fold(id, Some(row));
        }
    }

    /// After every step: a diff's caret where a jump went (`]c`, a click on a change), and its V-LINE and
    /// the rows picked the same: the picked ones if they changed since the last step (`]n`, `c`), else the
    /// caret's, however it moved.
    pub(super) fn settle_diff_carets(&mut self) {
        for view in self.viewers.values_mut().filter(|view| view.diff) {
            let (goes, was) = (view.goes.take(), view.on);
            let Some(doc) = view.file.as_ref().and_then(|file| self.buffers.get(file)) else { continue };
            let (Some(caret), buffer) = (view.caret.as_mut(), &doc.buffer) else { continue };
            let vim = view.vim.get_or_insert_default();
            if let Some(row) = goes.filter(|row| (*row as usize) < buffer.lines()) {
                vim.mode = Mode::Normal;
                *caret = Caret::at(vim_edit::first_non_blank(buffer, row as usize));
            }
            let row = |at: usize| buffer.line_of(at) as u32;
            // A thread in focus keeps its lines lit, not picked, until the caret leaves it.
            let lit = view.thread.is_some_and(|(_, at)| [caret.anchor, caret.head] == [at, at]) && !vim.mode.visual();
            match view.select {
                _ if view.select == view.picked && !lit => {
                    view.thread = None;
                    view.select = (vim.mode == Mode::VisualLine).then(|| [row(caret.anchor), row(caret.head)]);
                }
                Some(_) if view.thread.is_some() => vim.mode = Mode::Normal,
                Some([from, to]) => {
                    if vim.mode != Mode::VisualLine || [row(caret.anchor), row(caret.head)] != [from, to] {
                        vim.mode = Mode::VisualLine;
                        let [from, to] = [from, to].map(|row| vim_edit::first_non_blank(buffer, row as usize));
                        *caret = Caret::span(from, to, None);
                    }
                }
                None if vim.mode == Mode::VisualLine => {
                    vim.mode = Mode::Normal;
                    *caret = Caret::at(caret.head);
                }
                None => {}
            }
            view.picked = view.select;
            view.on = Some(buffer.line_of(caret.head) as u32);
            // The change gone to is left by a move.
            if goes.is_none() && was.is_some() && view.on != was {
                (view.change, view.past) = (None, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caret::Pointer;
    use crate::model::{Action, Origin};
    use crate::viewer::Read;
    use crate::wraps::Wrap;

    const PATH: &str = "/w/app/src/main.rs";
    // Rows 3 and 4 are a change, 9 another; 5 to 8 fold.
    const ROWS: &str = "use a;\n\nfn one() {\n    old();\n    new(x, y);\n}\n\nfn two() {\n    go();\n    more();\n}";

    fn read(m: &mut Model, id: PaneId) {
        let read = Read::Diff {
            rows: 11,
            hunks: vec![3, 9],
            ends: vec![4, 9],
            added: 2,
            removed: 1,
            cut: false,
            gone: false,
            folds: vec![[5, 8]],
            moved: Vec::new(),
        };
        m.update(Action::ViewerRead { pane: id, path: PATH.into(), read }.sent_by(Origin::System));
        text(m, id, ROWS);
    }

    fn text(m: &mut Model, id: PaneId, text: &str) {
        let text =
            Action::ViewerText { pane: id, path: PATH.into(), file: PATH.into(), text: text.into(), stamp: None };
        m.update(text.sent_by(Origin::System));
    }

    fn opened() -> (Model, PaneId) {
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: PATH.into(), beside: None });
        let id = m.focused.unwrap_or_default();
        read(&mut m, id);
        m.viewers.get_mut(&id).unwrap().page = 20;
        (m, id)
    }

    fn keys(m: &mut Model, keys: &str) {
        for key in keys.split(' ') {
            m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::User));
        }
    }

    /// The caret's row and column.
    fn at(m: &Model, id: PaneId) -> (usize, usize) {
        let (buffer, head) = (m.viewer_buffer(id).unwrap(), m.viewer(id).unwrap().caret.as_ref().unwrap().head);
        let line = buffer.line_of(head);
        (line, head - buffer.line_start(line))
    }

    /// `gm` as in a file typed into: the caret's line, or the lines picked.
    #[test]
    fn gm_comments_on_a_diffs_line_or_the_lines_picked() {
        let (mut m, id) = opened();
        let comment = |m: &mut Model, at: &str, words: &str| {
            keys(m, at);
            assert!(m.viewer_takes("m") && m.viewer_pending().as_deref() == Some("g"), "{at}");
            keys(m, "m");
            assert!(
                matches!(m.inline_input, Some(crate::inline_input::InlineInput::Comment { .. })),
                "{at}: its field"
            );
            m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert(words.into()) }.sent_by(Origin::User));
            m.update(Action::InlineSubmit.sent_by(Origin::User));
        };
        // Under the user's name: no client's.
        for typed in ["g", "3 g", "y g"] {
            keys(&mut m, typed);
            let by_client = Action::ViewerKey { key: "m".into() };
            assert!(typed == "y g" || m.refusal(&by_client, Origin::Socket).is_some(), "{typed}");
            m.update(by_client.sent_by(Origin::Socket));
            assert!(m.inline_input.is_none(), "{typed}");
            keys(&mut m, "escape");
        }
        // Its line alone, also at the change `]c` went to: `c` takes that whole.
        comment(&mut m, "g g ] c g", "one");
        comment(&mut m, "g g V j g", "two");
        assert_eq!(m.viewer_mode(id), Some(Mode::Normal), "Visual ends as it takes its lines");
        comment(&mut m, "9 G v j g", "three");
        let said = |m: &Model| -> Vec<_> { m.viewer_comments(id).iter().map(|c| (c.rows, c.said.join(" "))).collect() };
        let [one, two, three] = ["one", "two", "three"].map(String::from);
        assert_eq!(said(&m), [([0, 1], two.clone()), ([3, 3], one.clone()), ([8, 9], three.clone())]);
        // Picked upward, the caret stays at the end it went to.
        keys(&mut m, "7 G V k k g m");
        assert_eq!((at(&m, id).0, m.viewer(id).unwrap().selected()), (4, Some([4, 6])));
        m.update(Action::InlineCancel.sent_by(Origin::User));
        assert_eq!(at(&m, id).0, 4);
        keys(&mut m, "escape");
        // On one: gone to, then written again.
        keys(&mut m, "g g escape g g g m");
        assert!(m.inline_input.is_none() && m.thread_takes(id, "r"));
        comment(&mut m, "g", "!");
        assert_eq!(said(&m), [([0, 1], "two!".into()), ([3, 3], one), ([8, 9], three)]);
    }

    #[test]
    fn a_diff_opens_with_its_caret_on_the_first_change_and_vims_motions_move_it() {
        let (mut m, id) = opened();
        // The setting is off: nothing is typed in a diff, so its letters are vim's all the same.
        assert!(!m.vim);
        assert_eq!(at(&m, id), (3, 4));
        for (key, to) in [
            ("j", (4, 4)),
            ("w", (4, 7)),
            ("f y", (4, 11)),
            ("k", (3, 9)),
            ("g g", (0, 0)),
            ("5 j", (5, 0)),
            ("G", (10, 0)),
        ] {
            keys(&mut m, key);
            assert_eq!(at(&m, id), to, "{key}");
        }
        keys(&mut m, "/ m o r e enter");
        assert_eq!(at(&m, id), (9, 4), "a search");
        keys(&mut m, "ctrl-o");
        assert_eq!(at(&m, id), (10, 0), "back from it");
    }

    #[test]
    fn a_diffs_own_keys_come_first_and_the_caret_goes_along() {
        let (mut m, id) = opened();
        keys(&mut m, "] c");
        assert_eq!((at(&m, id), m.viewer(id).unwrap().change), ((9, 4), Some(9)));
        keys(&mut m, "k [ c");
        assert_eq!(at(&m, id), (3, 4), "from the caret, not the view's top");
        keys(&mut m, "g b");
        assert!(m.viewer(id).unwrap().before, "its other side");
        assert_eq!(at(&m, id), (3, 4));
        // `f` waits for its character: no key of the diff's.
        keys(&mut m, "j 0 f c");
        assert_eq!((at(&m, id), m.inline_input.is_some()), ((4, 0), false));
    }

    #[test]
    fn nothing_changes_a_diffs_rows() {
        let (mut m, id) = opened();
        assert_eq!(m.keyboard_editor(), None);
        for key in [
            "x",
            "p",
            "d d",
            "i",
            "a",
            "o",
            "r z",
            "J",
            "~",
            ".",
            "u",
            "> >",
            "backspace",
            "cmd-x",
            "ctrl-v",
            "D",
            "ctrl-a",
            "ctrl-x",
        ] {
            keys(&mut m, key);
            assert_eq!(m.viewer_mode(id), Some(Mode::Normal), "{key}");
        }
        let typed = crate::caret::Input::Type { text: "z".into(), over: None, mark: false };
        m.update(Action::ViewerInput { input: typed, at: 0 }.sent_by(Origin::User));
        assert_eq!(m.viewer_buffer(id).map(Buffer::text), Some(ROWS));
        assert_eq!(m.unsaved_texts().count(), 0);
    }

    #[test]
    fn v_line_picks_the_rows_c_comments_on_and_c_alone_takes_the_carets() {
        let (mut m, id) = opened();
        keys(&mut m, "g g V 2 j");
        assert_eq!(m.viewer(id).unwrap().select, Some([0, 2]));
        keys(&mut m, "o");
        assert_eq!(m.viewer(id).unwrap().select, Some([2, 0]));
        keys(&mut m, "c");
        assert!(m.inline_input.is_some(), "a field for the comment");
        m.inline_input = None;
        m.viewers.get_mut(&id).unwrap().select = None;
        keys(&mut m, "escape");
        assert_eq!(m.viewer_mode(id), Some(Mode::Normal));
        keys(&mut m, "g g j j c");
        assert_eq!(m.viewer(id).unwrap().selected(), Some([2, 2]));
        // Characters picked: their lines.
        let (mut m, id) = opened();
        keys(&mut m, "g g v j");
        assert_eq!((m.viewer(id).unwrap().select, m.viewer_mode(id)), (None, Some(Mode::Visual)));
        keys(&mut m, "c");
        assert_eq!(m.viewer(id).unwrap().selected(), Some([0, 1]));
    }

    #[test]
    fn folded_rows_are_one_to_j_and_open_to_a_search() {
        let (mut m, id) = opened();
        keys(&mut m, "z M");
        assert_eq!(m.viewer(id).unwrap().insets.folds(), [[5, 8]]);
        keys(&mut m, "j j");
        assert_eq!(at(&m, id).0, 5, "the fold's row");
        keys(&mut m, "j");
        assert_eq!(at(&m, id).0, 9, "over it");
        keys(&mut m, "k k");
        assert_eq!(at(&m, id).0, 4);
        keys(&mut m, "/ t w o enter");
        assert_eq!((at(&m, id).0, m.viewer(id).unwrap().insets.folds().len()), (7, 0));
    }

    #[test]
    fn read_again_the_caret_stays_and_another_text_takes_none() {
        let (mut m, id) = opened();
        keys(&mut m, "g g j j w");
        let was = at(&m, id);
        read(&mut m, id);
        assert_eq!(at(&m, id), was);
        // Rows and text of two reads: no caret on the wrong line.
        text(&mut m, id, "one\ntwo");
        assert_eq!(m.viewer_buffer(id).map(Buffer::lines), Some(11));
    }

    #[test]
    fn only_the_user_takes_a_diffs_text() {
        let (mut m, id) = opened();
        for key in ["y", "y"] {
            m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::Socket));
        }
        assert!(m.register.text.is_empty());
        keys(&mut m, "y y");
        assert_eq!(m.register.text, "    old();\n");
        assert_eq!(at(&m, id).0, 3);
    }

    #[test]
    fn rows_picked_follow_the_caret_however_it_moves() {
        let select = |m: &Model, id: PaneId| m.viewer(id).unwrap().select;
        let point = |m: &mut Model, id: PaneId, line: u32, pointer: Pointer| {
            m.update(Action::ViewerPoint { pane: id, line, column: 0, pointer }.sent_by(Origin::User));
        };
        let (mut m, id) = opened();
        keys(&mut m, "g g V shift-down");
        assert_eq!(select(&m, id), Some([0, 1]), "an arrow with shift");
        keys(&mut m, "pagedown");
        assert_eq!(select(&m, id), Some([0, 10]), "a page");
        point(&mut m, id, 2, Pointer::Down { clicks: 1, shift: false });
        assert_eq!((select(&m, id), at(&m, id).0, m.viewer_mode(id)), (None, 2, Some(Mode::Normal)), "a click");
        keys(&mut m, "V");
        point(&mut m, id, 4, Pointer::Down { clicks: 1, shift: true });
        assert_eq!(select(&m, id), Some([2, 4]), "a click with shift");
        keys(&mut m, "escape cmd-a");
        assert_eq!(select(&m, id), Some([0, 10]), "all");
    }

    #[test]
    fn counts_go_with_gg_and_esc_and_space_pages() {
        let (mut m, id) = opened();
        keys(&mut m, "3 g g");
        assert_eq!(at(&m, id).0, 2);
        keys(&mut m, "v 3 escape j");
        assert_eq!((at(&m, id).0, m.viewer_mode(id)), (3, Some(Mode::Normal)), "one row, not three");
        keys(&mut m, "space");
        assert_eq!(at(&m, id).0, 10);
        keys(&mut m, "home");
        assert_eq!(at(&m, id).0, 0);
        keys(&mut m, "end");
        assert_eq!(at(&m, id).0, 10);
    }

    #[test]
    fn an_empty_last_row_is_gone_to() {
        let (mut m, id) = opened();
        text(&mut m, id, "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n");
        keys(&mut m, "G");
        assert_eq!(at(&m, id), (10, 0));
    }

    #[test]
    fn a_fold_that_ends_the_file_is_picked_whole_and_wrapped_rows_are_stepped() {
        let (mut m, id) = opened();
        let Read::Diff { folds, .. } = &mut m.viewers.get_mut(&id).unwrap().read else { panic!() };
        *folds = vec![[6, 10]];
        keys(&mut m, "z M 6 G V j");
        assert_eq!(m.viewer(id).unwrap().select, Some([5, 10]));
        keys(&mut m, "k escape");
        assert_eq!(at(&m, id).0, 5);
        let wraps = vec![Wrap { line: 4, starts: vec![6], indent: 0 }];
        m.update(Action::ViewerWraps { pane: id, wraps, size: None, edited: false }.sent_by(Origin::System));
        keys(&mut m, "g g 4 G down");
        assert_eq!(at(&m, id).0, 4);
        keys(&mut m, "down");
        assert_eq!(at(&m, id).0, 4, "its second row");
        keys(&mut m, "down down down");
        assert_eq!(at(&m, id).0, 6, "the fold, and no further");
        keys(&mut m, "up up up");
        assert_eq!(at(&m, id).0, 4);
    }

    #[test]
    fn a_caret_scrolled_off_is_not_where_the_view_is() {
        let (mut m, id) = opened();
        m.update(Action::ViewerScrolled { pane: id, top: 7, most: 8, page: 2 }.sent_by(Origin::System));
        assert_eq!((at(&m, id).0, m.viewer(id).unwrap().here()), (3, 7));
        // `c` of a `f c` is the search's, for a client too.
        for key in ["f", "c"] {
            assert!(!m.thread_keyed(key), "{key}");
            m.update(Action::ViewerKey { key: key.into() }.sent_by(Origin::Socket));
        }
    }
}
