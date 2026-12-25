//! Several cursors in an editable viewer: ⌥ click and ⌥⇧↓ ⌥⇧↑ make one, and each key runs at every one of
//! them, one undo step in all. The main one, made last, is the view's, and vim's register, search
//! and `.`; Esc leaves it alone. Where they are, and which meet: `crate::cursors`.

use super::{Effect, Model, PaneId};
use crate::caret::{Caret, Input, Move};
use crate::cursors::{Cursor, taken};
use crate::vim_change::Small;
use crate::vim_edit::{self, Command, Mode};
use crate::vim_op::{self, Op, Register};

/// The way `key` makes one more cursor: on the line below (true) or above.
pub(super) fn adds(key: &str) -> Option<bool> {
    match key {
        "alt-shift-down" => Some(true),
        "alt-shift-up" => Some(false),
        _ => None,
    }
}

/// What several cursors took, in the text's order, as one: lines whole, else a line each.
fn joined(took: &[Register]) -> Register {
    let took: Vec<&Register> = took.iter().filter(|r| !r.text.is_empty()).collect();
    let lines = took.iter().all(|r| r.lines);
    let text: Vec<&str> = took.iter().map(|r| r.text.as_str()).collect();
    Register { text: text.join(if lines { "" } else { "\n" }), lines }
}

impl Model {
    /// Viewer `pane`'s cursors beside its main one: each one's caret and what it selects, as
    /// `viewer_visual` has it.
    pub fn viewer_others(&self, pane: PaneId) -> Vec<(&Caret, Option<(std::ops::Range<usize>, bool)>)> {
        let Some((view, doc)) = self.viewer(pane).zip(self.doc(pane)) else { return Vec::new() };
        let mode = self.viewer_mode(pane).filter(|mode| mode.visual());
        let visual =
            |c: &Caret| mode.map(|m| (vim_edit::selected(&doc.buffer, c.anchor, c.head, m), m == Mode::VisualLine));
        view.cursors.others.iter().map(|cursor| (&cursor.caret, visual(&cursor.caret))).collect()
    }

    /// Where viewer `id`'s cursors are, the main one's last: Visual's at its start.
    fn cursor_heads(&self, id: PaneId) -> Vec<usize> {
        let visual = self.viewer_mode(id).is_some_and(Mode::visual);
        let at = |c: &Caret| if visual { c.anchor.min(c.head) } else { c.head };
        let Some(view) = self.viewer(id) else { return Vec::new() };
        view.cursors.others.iter().map(|cursor| &cursor.caret).chain(&view.caret).map(at).collect()
    }

    /// Each of viewer `id`'s cursors' place among them in the text, by its turn.
    fn cursor_ranks(&self, id: PaneId) -> Vec<usize> {
        let heads = self.cursor_heads(id);
        heads.iter().map(|at| heads.iter().filter(|other| *other < at).count()).collect()
    }

    /// The main cursor's place taken by the `n`th other, or given back.
    fn cursor_swap(&mut self, id: PaneId, n: usize) {
        let Some(view) = self.viewers.get_mut(&id) else { return };
        let (Some(caret), Some(cursor)) = (view.caret.as_mut(), view.cursors.others.get_mut(n)) else { return };
        std::mem::swap(caret, &mut cursor.caret);
        std::mem::swap(&mut view.cursors.taken, &mut cursor.taken);
        if let Some(vim) = view.vim.as_mut() {
            std::mem::swap(&mut vim.replaced, &mut cursor.replaced);
        }
    }

    /// `from` kept for the `n`th other of viewer `id`'s cursors; what it had.
    fn cursor_from(&mut self, id: PaneId, n: usize, from: usize) -> Option<usize> {
        let cursor = self.viewers.get_mut(&id)?.cursors.others.get_mut(n)?;
        Some(std::mem::replace(&mut cursor.from, from))
    }

    /// `turn` run at each of viewer `id`'s cursors, given its number, the main one's last; what they change
    /// is one undo step, which keeps where they were.
    pub(super) fn at_each(
        &mut self,
        id: PaneId,
        effects: &mut Vec<Effect>,
        mut turn: impl FnMut(&mut Self, usize, &mut Vec<Effect>),
    ) {
        let heads = self.cursor_heads(id);
        let count = heads.len().saturating_sub(1);
        let Some((view, doc)) = self.view_doc(id).filter(|_| count > 0) else { return turn(self, 0, effects) };
        let mode = view.vim.as_ref().map(|vim| vim.mode);
        // Each goes on from the step open at the main one, or none does.
        let (run, goes_on) = (doc.run, doc.after == view.caret.as_ref().map(|c| c.head));
        let (since, version) = (doc.buffer.next_step(), doc.buffer.version());
        let repeat = self.repeat.clone();
        // Where what the main one types starts: the main one waits in the place of the one whose turn it is.
        let mut from = repeat.as_ref().map_or(0, |repeat| repeat.from);
        for n in 0..=count {
            let own = self.cursor_from(id, n, from).unwrap_or(from);
            self.repeat = repeat.clone();
            if let Some(repeat) = &mut self.repeat {
                repeat.from = own;
            }
            self.cursor_swap(id, n);
            if let Some((view, doc)) = self.view_doc(id) {
                view.cursors.aside = n < count;
                if let (Some(vim), Some(mode)) = (view.vim.as_mut(), mode) {
                    vim.mode = mode;
                }
                (doc.run, doc.after) = (run, view.caret.as_ref().map(|c| c.head).filter(|_| goes_on));
            }
            if n == count {
                turn(self, n, effects);
                break;
            }
            // The main one says what they all did.
            turn(self, n, &mut Vec::new());
            let own = self.repeat.as_ref().map_or(0, |repeat| repeat.from);
            from = self.cursor_from(id, n, own).unwrap_or(from);
            self.cursor_swap(id, n);
        }
        self.cursors_meet(id);
        let now = self.cursor_heads(id);
        if let Some((_, doc)) = self.view_doc(id)
            && doc.buffer.version() != version
        {
            doc.buffer.join(since, [heads, now]);
        }
    }

    /// Viewer `id`'s cursors that meet are one.
    fn cursors_meet(&mut self, id: PaneId) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let (Some(main), vim, buffer) = (view.caret.as_mut(), view.vim.as_ref(), &doc.buffer) else { return };
        let mode = vim.map(|vim| vim.mode).filter(|mode| *mode != Mode::Normal && !mode.types());
        // Out of Insert none is past its line's last character: two may be on it.
        if vim.is_some_and(|vim| !vim.mode.types()) {
            for caret in view.cursors.others.iter_mut().map(|cursor| &mut cursor.caret).chain([&mut *main]) {
                caret.head = vim_edit::normal_at(buffer, caret.head);
                if mode.is_none() && vim.is_some_and(|vim| vim.mode == Mode::Normal) {
                    caret.anchor = caret.head;
                }
            }
        }
        view.cursors.meet(main, |c| match mode {
            Some(mode) => vim_edit::selected(buffer, c.anchor, c.head, mode),
            None => c.selection(),
        });
    }

    /// After every step: other cursors only beside a main one, within the text, none twice.
    pub(super) fn settle_cursors(&mut self) {
        let several: Vec<PaneId> =
            self.viewers.iter().filter(|(_, view)| !view.cursors.is_empty()).map(|(id, _)| *id).collect();
        for id in several {
            let Some((view, doc)) = self.view_doc(id).filter(|(view, _)| view.caret.is_some()) else {
                self.viewers.entry(id).and_modify(|view| view.cursors.others.clear());
                continue;
            };
            for cursor in &mut view.cursors.others {
                let caret = &mut cursor.caret;
                (caret.anchor, caret.head) = (doc.buffer.snap(caret.anchor), doc.buffer.snap(caret.head));
            }
            self.cursors_meet(id);
        }
    }

    /// Viewer `id`'s cursors as an undo step left them (`heads`, the main one's last); one with none.
    pub(super) fn cursors_back(&mut self, id: PaneId, heads: &[usize]) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let others = heads.split_last().map_or(&[][..], |(_, others)| others);
        let at = |at: &usize| Cursor { caret: Caret::at(doc.buffer.snap(*at)), ..Cursor::default() };
        view.cursors.others = others.iter().map(at).collect();
    }

    /// Viewer `id`'s other cursors moved as many lines as a page moved its main one, on `was` before.
    pub(super) fn cursors_paged(&mut self, id: PaneId, was: Option<usize>) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let (Some(was), Some(now), buffer) = (was, view.caret.as_ref(), &doc.buffer) else { return };
        let by = buffer.line_of(now.head) as i64 - was as i64;
        let visual = view.vim.as_ref().is_some_and(|vim| vim.mode.visual());
        let last = if view.vim.is_some() { vim_edit::last_line(buffer) } else { buffer.lines() - 1 };
        for cursor in view.cursors.others.iter_mut().filter(|_| by != 0) {
            let caret = &cursor.caret;
            let line = (buffer.line_of(caret.head) as i64 + by).clamp(0, last as i64);
            let paged = caret.paged(buffer, line as usize);
            cursor.caret = if visual { Caret::span(caret.anchor, paged.head, paged.goal) } else { paged };
        }
    }

    /// ⌥ click in viewer `id` at byte `at`: a cursor there, the main one now; one there already goes,
    /// unless it is alone.
    pub(super) fn cursor_turn(&mut self, id: PaneId, at: usize) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let types = view.vim.as_ref().is_none_or(|vim| vim.mode.types());
        let at = if types { doc.buffer.snap(at) } else { vim_edit::normal_at(&doc.buffer, at) };
        let others = &mut view.cursors.others;
        if let Some(n) = others.iter().position(|cursor| cursor.caret.head == at) {
            others.remove(n);
        } else if view.caret.as_ref().is_some_and(|main| main.head == at) {
            // The one made before it is the main one.
            if let Some(cursor) = others.pop() {
                view.caret = Some(cursor.caret);
                if let Some(vim) = view.vim.as_mut() {
                    vim.replaced = cursor.replaced;
                }
            }
        } else {
            self.cursor_made(id, Caret::at(at));
        }
    }

    /// One more cursor in viewer `id`, the main one now.
    fn cursor_made(&mut self, id: PaneId, now: Caret) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        doc.after = None;
        let Some(caret) = view.caret.replace(now) else { return };
        let mut made = Cursor { caret, ..Cursor::default() };
        if let Some(vim) = view.vim.as_mut() {
            made.replaced = std::mem::take(&mut vim.replaced);
            vim.clear();
            if vim.mode.visual() {
                vim.mode = Mode::Normal;
            }
        }
        view.cursors.others.push(made);
    }

    /// ⌥⇧↓ (`below`) or ⌥⇧↑ in viewer `id`: one more cursor, on the line past the lowest or the highest.
    pub(super) fn cursor_beside(&mut self, id: PaneId, below: bool, effects: &mut Vec<Effect>) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let buffer = &doc.buffer;
        let all = view.cursors.others.iter().map(|cursor| &cursor.caret).chain(&view.caret);
        let Some(from) = (if below { all.max_by_key(|c| c.head) } else { all.min_by_key(|c| c.head) }) else { return };
        let last = if view.vim.is_some() { vim_edit::last_line(buffer) } else { buffer.lines() - 1 };
        let line = buffer.line_of(from.head);
        if if below { line >= last } else { line == 0 } {
            return;
        }
        let now = from.moved(buffer, if below { Move::Down } else { Move::Up }, false);
        self.cursor_made(id, now.clone());
        self.vim_put(id, now, effects);
    }

    /// Before `command` changes viewer `id`'s text: what it takes at each cursor, once however many take it.
    /// Those whose texts are over one another are one.
    fn cursors_take(&mut self, id: PaneId, command: &Command) {
        let count = self.viewer(id).map_or(0, |view| view.cursors.others.len());
        let command = self.vim_seen(id, command.clone());
        let mut all: Vec<(usize, vim_op::Region)> = Vec::new();
        for n in 0..=count {
            self.cursor_swap(id, n);
            let region = match &command {
                Command::Operate { op, over, count } => self.vim_region(id, *op, over, *count),
                // `J` on one line twice is once.
                Command::Small { small: Small::Join, .. } => self.vim_line(id),
                _ => None,
            };
            self.cursor_swap(id, n);
            all.extend(region.map(|region| (n, region)));
        }
        all.sort_by_key(|(n, region)| (region.range.start, *n));
        let mut gone = Vec::new();
        let mut kept: Vec<(usize, vim_op::Region)> = Vec::new();
        for (n, region) in all {
            match kept.last_mut().filter(|(_, was)| region.range.start < was.range.end) {
                Some((was, over)) => {
                    gone.push(n.min(*was));
                    *was = n.max(*was);
                    over.range.end = over.range.end.max(region.range.end);
                }
                None => kept.push((n, region)),
            }
        }
        let Some(view) = self.viewers.get_mut(&id) else { return };
        if matches!(command, Command::Operate { .. }) {
            let of = |n: usize| Some(kept.iter().find(|(at, _)| *at == n).map(|(_, region)| taken(region)));
            view.cursors.taken = of(count);
            view.cursors.others.iter_mut().enumerate().for_each(|(n, cursor)| cursor.taken = of(n));
        }
        let mut n = 0..;
        view.cursors.others.retain(|_| n.next().is_some_and(|n| !gone.contains(&n)));
    }

    /// Vim's `command` at each of viewer `id`'s cursors. Each takes and puts text of its own; it is one
    /// text to a cursor alone.
    pub(super) fn vim_run(&mut self, id: PaneId, command: Command, effects: &mut Vec<Effect>) {
        if self.viewer(id).is_none_or(|view| view.cursors.is_empty()) || !command.at_each() {
            return self.vim_run_one(id, command, effects);
        }
        let visual = self.viewer_mode(id).is_some_and(Mode::visual);
        // `.`: what it does again; over as much text as Visual's, each one its own.
        let (does, extent) = match &command {
            Command::Repeat { count } => self.vim_repeats(*count),
            command => (command.clone(), false),
        };
        if !extent && !matches!(does, Command::Operate { op: Op::Yank, .. }) {
            self.cursors_take(id, &does);
        }
        let takes = matches!(does, Command::Operate { .. });
        let swaps = visual && matches!(does, Command::Put { .. });
        let ranks = self.cursor_ranks(id);
        let had = (self.register.clone(), std::mem::take(&mut self.registers));
        let mut took = vec![Register::default(); ranks.len()];
        let mut again = None;
        self.at_each(id, effects, |m, n, effects| {
            let was = m.doc(id).map(|doc| doc.buffer.version());
            m.register = match had.1.get(ranks[n]).filter(|_| had.1.len() == ranks.len()) {
                _ if takes => Register::default(),
                Some(own) => own.clone(),
                None => had.0.clone(),
            };
            m.vim_run_one(id, command.clone(), effects);
            took[ranks[n]] = std::mem::take(&mut m.register);
            // `.` is what changed the text, though the main one had nothing to change.
            if m.doc(id).map(|doc| doc.buffer.version()) != was || m.viewer_mode(id).is_some_and(Mode::types) {
                again = m.repeat.clone();
            }
        });
        if again.is_some() {
            self.repeat = again;
        }
        (self.register, self.registers) = match (takes || swaps) && took.iter().any(|r| !r.text.is_empty()) {
            true => (joined(&took), took),
            false => had,
        };
        for effect in effects.iter_mut() {
            if let Effect::Yanked { pane, text } = effect
                && *pane == id
            {
                *text = self.register.text.clone();
            }
        }
    }

    /// `input` at each of viewer `id`'s cursors. An input method composes at the main one; what it
    /// settles on goes in at all.
    pub(super) fn cursors_input(&mut self, id: PaneId, input: Input, at: u64, effects: &mut Vec<Effect>) {
        let Some((main, doc)) = self.viewer(id).and_then(|view| view.caret.clone()).zip(self.doc(id)) else { return };
        let kept = main.marked.clone().and_then(|marked| doc.buffer.text().get(marked)).map(String::from);
        let ranks = self.cursor_ranks(id);
        // As many lines as cursors: a line each.
        let lines: Vec<String> = match &input {
            Input::Paste { text } => text.lines().map(String::from).collect(),
            _ => Vec::new(),
        };
        let each = ranks.len() > 1 && lines.len() == ranks.len();
        self.at_each(id, effects, |m, n, effects| {
            let head = m.viewer(id).and_then(|view| view.caret.as_ref()).map_or(0, |c| c.head);
            let here = |to: usize| (head + to).saturating_sub(main.head);
            let input = match &input {
                Input::Paste { .. } if each => Input::Paste { text: lines[ranks[n]].clone() },
                // Its place moved by what the others typed before it.
                Input::Type { text, over, mark } if n + 1 >= ranks.len() => {
                    Input::Type { text: text.clone(), over: over.map(|over| over.map(here)), mark: *mark }
                }
                input if n + 1 >= ranks.len() => input.clone(),
                Input::Type { mark: true, .. } => return,
                // Composed and taken back.
                Input::Type { text, .. } if text.is_empty() && kept.is_some() => return,
                Input::Type { text, over, .. } => {
                    // An accent over the letter just typed: over each one's.
                    let own = over.filter(|over| kept.is_none() && main.selection() != (over[0]..over[1]));
                    Input::Type { text: text.clone(), over: own.map(|over| over.map(here)), mark: false }
                }
                Input::Unmark => match &kept {
                    Some(text) => Input::Type { text: text.clone(), over: None, mark: false },
                    None => return,
                },
                input => input.clone(),
            };
            m.viewer_input_one(id, input, at, effects);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caret::Pointer;
    use crate::layout::Axis;
    use crate::model::{Action, Origin};
    use crate::viewer::Read;

    const PATH: &str = "/w/app/src/main.rs";

    fn opened(text: &str, vim: bool) -> (Model, PaneId) {
        let mut m = Model::default();
        let settings = if vim { r#"{"editor": {"vim": true}}"# } else { "{}" };
        m.update(Action::SettingsRead { text: settings.into(), written: false }.sent_by(Origin::System));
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
        let lines = text.lines().count() as u32;
        let read = Read::Shown { lines };
        m.update(Action::ViewerRead { pane: id, path: PATH.into(), read }.sent_by(Origin::System));
        let (path, file) = (PATH.into(), PATH.into());
        m.update(Action::ViewerText { pane: id, path, file, text: text.into(), stamp: None }.sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 90, page: 12 }.sent_by(Origin::System));
        (m, id)
    }

    /// The text with each cursor in it: `|` before the main one, `¦` before the others.
    fn shown(m: &Model, id: PaneId) -> String {
        let (Some(view), Some(buffer)) = (m.viewer(id), m.viewer_buffer(id)) else { return String::new() };
        let mut heads: Vec<(usize, char)> = view.cursors.others.iter().map(|c| (c.caret.head, '¦')).collect();
        heads.extend(view.caret.as_ref().map(|c| (c.head, '|')));
        heads.sort();
        let mut text = buffer.text().to_string();
        heads.iter().rev().for_each(|(at, mark)| text.insert(*at, *mark));
        text
    }

    fn input(m: &mut Model, input: Input) {
        m.update(Action::ViewerInput { input, at: 0 });
    }

    /// Each key pressed, or typed where that is text.
    fn keys(m: &mut Model, keys: &str) -> Vec<Effect> {
        let mut effects = Vec::new();
        for key in keys.split(' ') {
            let id = m.focused.unwrap_or_default();
            match m.viewer_mode(id).is_none_or(Mode::types) && key.chars().count() == 1 {
                true => input(m, Input::Type { text: key.into(), over: None, mark: false }),
                false => effects.extend(m.update(Action::ViewerKey { key: key.into() })),
            }
        }
        effects
    }

    fn click(m: &mut Model, id: PaneId, [line, column]: [u32; 2], pointer: Pointer) {
        m.update(Action::ViewerPoint { pane: id, line, column, pointer });
    }

    /// Vim on `text`, a cursor at each of `at` (line, column), the last the main one.
    fn at(text: &str, at: &[[u32; 2]]) -> (Model, PaneId) {
        let (mut m, id) = opened(text, true);
        click(&mut m, id, at[0], Pointer::Down { clicks: 1, shift: false });
        click(&mut m, id, at[0], Pointer::Up);
        at[1..].iter().for_each(|at| click(&mut m, id, *at, Pointer::Another));
        (m, id)
    }

    #[test]
    fn option_click_makes_a_cursor_and_takes_one_away() {
        let (mut m, id) = at("one\ntwo\nsix\n", &[[0, 1], [1, 1], [2, 1]]);
        assert_eq!(shown(&m, id), "o¦ne\nt¦wo\ns|ix\n");
        click(&mut m, id, [0, 1], Pointer::Another);
        assert_eq!(shown(&m, id), "one\nt¦wo\ns|ix\n");
        // The main one: the one made before it is.
        click(&mut m, id, [2, 1], Pointer::Another);
        assert_eq!(shown(&m, id), "one\nt|wo\nsix\n");
        click(&mut m, id, [1, 1], Pointer::Another);
        assert_eq!(shown(&m, id), "one\nt|wo\nsix\n", "never the last");
        // Past a line's end, vim's last character: one there already goes.
        click(&mut m, id, [0, 2], Pointer::Another);
        click(&mut m, id, [0, 3], Pointer::Another);
        assert_eq!(shown(&m, id), "one\nt|wo\nsix\n");
        click(&mut m, id, [2, 0], Pointer::Another);
        click(&mut m, id, [0, 0], Pointer::Down { clicks: 1, shift: false });
        assert_eq!(shown(&m, id), "|one\ntwo\nsix\n", "a plain click: one again");
        let state = serde_json::to_value(m.viewer(id)).unwrap();
        assert!(state.get("cursors").is_none(), "{state}");
        click(&mut m, id, [1, 0], Pointer::Another);
        assert_eq!(serde_json::to_value(m.viewer(id)).unwrap()["cursors"], serde_json::json!([0]));
    }

    #[test]
    fn option_shift_arrows_make_one_past_the_lowest_and_the_highest() {
        let (mut m, id) = at("four\nx\nfour\nend\n", &[[1, 0]]);
        keys(&mut m, "alt-shift-down alt-shift-down alt-shift-up");
        assert_eq!(shown(&m, id), "|four\n¦x\n¦four\n¦end\n");
        keys(&mut m, "alt-shift-up alt-shift-down");
        assert_eq!(shown(&m, id), "|four\n¦x\n¦four\n¦end\n", "no line past the first or the last");
        // The column is kept across a shorter line.
        let (mut m, id) = at("four\nx\nfour\n", &[[0, 3]]);
        keys(&mut m, "alt-shift-down alt-shift-down");
        assert_eq!(shown(&m, id), "fou¦r\n¦x\nfou|r\n");
        // Only the user makes one.
        let key = Action::ViewerKey { key: "alt-shift-up".into() };
        m.update(key.sent_by(Origin::Socket));
        assert_eq!(shown(&m, id), "fou¦r\n¦x\nfou|r\n");
        // Modeless too.
        let (mut m, id) = opened("ab\ncd", false);
        keys(&mut m, "alt-shift-down x");
        assert_eq!(shown(&m, id), "x¦ab\nx|cd");
    }

    #[test]
    fn a_motion_moves_each_and_those_that_meet_are_one() {
        let (mut m, id) = at("one two\nsix ten\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "w");
        assert_eq!(shown(&m, id), "one ¦two\nsix |ten\n");
        keys(&mut m, "g g");
        assert_eq!(shown(&m, id), "|one two\nsix ten\n");
    }

    #[test]
    fn typing_goes_in_at_each_and_one_u_takes_it_back_with_the_cursors() {
        let (mut m, id) = at("one\ntwo\nsix\n", &[[0, 0], [1, 0], [2, 0]]);
        keys(&mut m, "i a b enter c backspace d escape");
        assert_eq!(shown(&m, id), "ab\n¦done\nab\n¦dtwo\nab\n|dsix\n");
        keys(&mut m, "l u");
        assert_eq!(shown(&m, id), "¦one\n¦two\n|six\n");
        keys(&mut m, "ctrl-r");
        assert_eq!(m.viewer(id).map(|view| view.cursors.others.len()), Some(2), "{}", shown(&m, id));
        keys(&mut m, "u A ! escape");
        assert_eq!(shown(&m, id), "one¦!\ntwo¦!\nsix|!\n");
        // Two on one line.
        let (mut m, id) = at("one two\n", &[[0, 0], [0, 4]]);
        keys(&mut m, "i a b escape");
        assert_eq!(shown(&m, id), "a¦bone a|btwo\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "¦one |two\n");
    }

    #[test]
    fn a_count_and_dot_are_each_ones_own() {
        let (mut m, id) = at("one\ntwo\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "3 i a b escape");
        assert_eq!(shown(&m, id), "ababa¦bone\nababa|btwo\n");
        let (mut m, id) = at("a b c\nd e f\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "c w x y escape w .");
        assert_eq!(shown(&m, id), "xy x¦y c\nxy x|y f\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "xy ¦b c\nxy |e f\n");
        // The main one with nothing to change: `.` is still that.
        let (mut m, id) = at("abc\n\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "x j k .");
        assert_eq!(shown(&m, id).replace(['|', '¦'], ""), "c\n\n");
    }

    #[test]
    fn a_line_goes_once_and_cursors_land_where_the_next_lines_are() {
        // Apart: each lands on the line that takes its place.
        let (mut m, id) = at("a\nb\nc\nd\ne\n", &[[0, 0], [2, 0]]);
        keys(&mut m, "d d");
        assert_eq!(shown(&m, id), "¦b\n|d\ne\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "¦a\nb\n|c\nd\ne\n");
        // Together: all on the next line, one now.
        let (mut m, id) = at("a\nb\nc\nd\ne\n", &[[0, 0], [2, 0], [1, 0]]);
        keys(&mut m, "d d");
        assert_eq!(shown(&m, id), "|d\ne\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "¦a\n|b\n¦c\nd\ne\n", "the lines and the cursors, the main one too");
        // Two on one line: it goes once.
        let (mut m, id) = at("one\ntwo\nsix\n", &[[0, 0], [0, 2]]);
        keys(&mut m, "d d");
        assert_eq!(shown(&m, id), "|two\nsix\n");
        // At the text's end.
        let (mut m, id) = at("a\nb\nc", &[[1, 0], [2, 0]]);
        keys(&mut m, "d d");
        assert_eq!(shown(&m, id), "|a");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "a\n¦b\n|c");
        // What one takes over another's, once: `dj`, `cw` in one word, `>>`, `J` and `g~~` on one line.
        for (from, places, press, to) in [
            ("a\nb\nc\nd\n", [[0, 0], [1, 0]], "d j", "|d\n"),
            ("word next\n", [[0, 0], [0, 2]], "c w x escape", "|x next\n"),
            ("word next\n", [[0, 0], [0, 2]], "d w", "|next\n"),
            ("ab\nc\n", [[0, 0], [0, 1]], "> >", "\t|ab\nc\n"),
            ("ab\nc\nd\n", [[0, 0], [0, 1]], "J", "ab| c\nd\n"),
            ("ab\nc\n", [[0, 0], [0, 1]], "g ~ ~", "|AB\nc\n"),
        ] {
            let (mut m, id) = at(from, &places);
            keys(&mut m, press);
            let now = shown(&m, id);
            assert_eq!(now.replace("  ", "\t").replace("\t\t", "\t"), to, "{press} in {from:?}");
        }
    }

    #[test]
    fn each_takes_its_own_text_and_puts_it_back() {
        let (mut m, id) = at("one x\ntwo y\n", &[[0, 0], [1, 0]]);
        let effects = keys(&mut m, "y w $ p");
        assert_eq!(shown(&m, id), "one xone¦ \ntwo ytwo| \n");
        let yanked =
            effects.iter().filter_map(|e| if let Effect::Yanked { text, .. } = e { Some(&**text) } else { None });
        assert_eq!(yanked.collect::<Vec<_>>(), ["one \ntwo "], "the clipboard once, with all");
        // To one alone, all of it; whole lines are lines.
        let (mut m, id) = at("a\nb\nc\nd\n", &[[0, 0], [2, 0]]);
        keys(&mut m, "y y escape G p");
        assert_eq!(shown(&m, id), "a\nb\nc\nd\n|a\nc\n");
        // One's since then is every one's.
        keys(&mut m, "g g y l alt-shift-down p");
        assert_eq!(shown(&m, id), "a¦a\nb|a\nc\nd\na\nc\n");
    }

    #[test]
    fn visual_grows_at_each_and_selections_that_meet_are_one() {
        let (mut m, id) = at("one two\nsix ten\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "v e");
        assert_eq!(m.viewer_copy().map(|(_, text)| text.to_string()), Some("one\nsix".into()));
        keys(&mut m, "d");
        assert_eq!(shown(&m, id), "¦ two\n| ten\n");
        let (mut m, id) = at("one two six\n", &[[0, 0], [0, 4]]);
        keys(&mut m, "v w w");
        assert_eq!(m.viewer(id).map(|view| view.cursors.others.len()), Some(0));
        assert_eq!(m.viewer_copy().map(|(_, text)| text.to_string()), Some("one two six".into()));
        // Esc: out of Visual, then one alone.
        let (mut m, id) = at("one\nsix\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "v l escape");
        assert_eq!((m.viewer_mode(id), shown(&m, id)), (Some(Mode::Normal), "o¦ne\ns|ix\n".into()));
        assert!(m.viewer_takes("escape"));
        keys(&mut m, "escape");
        assert_eq!(shown(&m, id), "one\ns|ix\n");
        assert!(!m.viewer_takes("escape"));
    }

    #[test]
    fn a_paste_of_as_many_lines_is_a_line_each() {
        let (mut m, id) = at("a\nb\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "i");
        input(&mut m, Input::Paste { text: "1\n2\n".into() });
        assert_eq!(shown(&m, id), "1¦a\n2|b\n");
        input(&mut m, Input::Paste { text: "xy".into() });
        assert_eq!(shown(&m, id), "1xy¦a\n2xy|b\n");
        keys(&mut m, "escape u u");
        assert_eq!(shown(&m, id), "¦a\n|b\n");
    }

    #[test]
    fn an_input_method_composes_at_the_main_one_and_lands_at_all() {
        let (mut m, id) = at("a\nb\n", &[[0, 0], [1, 0]]);
        keys(&mut m, "i");
        let compose = |text: &str| Input::Type { text: text.into(), over: None, mark: true };
        input(&mut m, compose("に"));
        assert_eq!(shown(&m, id), "¦a\nに|b\n");
        input(&mut m, Input::Type { text: "日".into(), over: None, mark: false });
        assert_eq!(shown(&m, id), "日¦a\n日|b\n");
        input(&mut m, compose("x"));
        input(&mut m, Input::Unmark);
        assert_eq!(shown(&m, id), "日x¦a\n日x|b\n");
        // An accent picked for the letter just typed: at each.
        let at = m.viewer(id).and_then(|v| v.caret.as_ref()).map_or(0, |c| c.head);
        input(&mut m, Input::Type { text: "é".into(), over: Some([at - 1, at]), mark: false });
        assert_eq!(shown(&m, id), "日é¦a\n日é|b\n");
        keys(&mut m, "escape u");
        assert_eq!(shown(&m, id), "¦a\n|b\n");
    }

    #[test]
    fn replace_puts_back_at_each() {
        let (mut m, id) = at("abcd\nefgh\n", &[[0, 0], [1, 1]]);
        keys(&mut m, "R x y backspace");
        assert_eq!(shown(&m, id), "x¦bcd\nex|gh\n");
        keys(&mut m, "backspace");
        assert_eq!(shown(&m, id), "¦abcd\ne|fgh\n");
    }

    #[test]
    fn a_page_moves_them_all_and_the_view_stays_with_the_main_one() {
        let text = "line\n".repeat(60);
        let (mut m, id) = at(&text, &[[0, 0], [2, 0]]);
        keys(&mut m, "ctrl-d");
        let lines = |m: &Model| {
            let buffer = m.viewer_buffer(id).unwrap();
            m.cursor_heads(id).iter().map(|at| buffer.line_of(*at)).collect::<Vec<_>>()
        };
        let now = lines(&m);
        assert_eq!(now[1] - now[0], 2, "{now:?}");
        assert!(now[0] > 0);
        // One far away moves the view nowhere.
        let (mut m, id) = at(&text, &[[50, 0], [2, 0]]);
        keys(&mut m, "x l i z escape");
        assert_eq!(m.viewer(id).map(|view| view.top), Some(0));
    }

    #[test]
    fn a_change_made_by_one_alone_is_taken_back_by_one_alone() {
        let (mut m, id) = at("abc\ndef\n", &[[0, 0]]);
        keys(&mut m, "x alt-shift-down x");
        assert_eq!(shown(&m, id), "¦c\n|ef\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "¦bc\n|def\n");
        keys(&mut m, "u");
        assert_eq!(shown(&m, id), "|abc\ndef\n");
    }
}
