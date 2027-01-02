//! Vim's keys in an editable viewer (`editor.vim`): Normal mode's motions, counts and search,
//! Visual's selection, the ways into Insert and Esc out. Off, the editor is modeless and none of
//! this runs. The keys' grammar and motions: `crate::vim_edit`. Design: `docs/ai/editor/plan.md`.

use super::editing::Run;
use super::language::Step;
use super::vim_repeat::Extent;
use super::{Effect, Model, PaneId};
use crate::caret::{self, Caret};
use crate::viewer::Viewer;
use crate::vim_change::{self, Small};
use crate::vim_edit::{self, Command, Enter, Mode};
use crate::vim_object;
use crate::vim_op::{self, Op, Over, Region};
use crate::vim_places::{byte, place};
use unicode_segmentation::UnicodeSegmentation;

impl Model {
    /// Viewer `pane`'s vim mode, while vim has its keys.
    pub fn viewer_mode(&self, pane: PaneId) -> Option<Mode> {
        Some(self.viewer(pane)?.vim.as_ref()?.mode)
    }

    /// The search typed in viewer `pane` (`/foo`), for its foot.
    pub fn viewer_search(&self, pane: PaneId) -> Option<String> {
        self.viewer(pane)?.vim.as_ref()?.search()
    }

    /// Viewer `pane`'s Visual selection, both ends' characters in it, and whether it is of lines.
    pub fn viewer_visual(&self, pane: PaneId) -> Option<(std::ops::Range<usize>, bool)> {
        let mode = self.viewer_mode(pane).filter(|mode| mode.visual())?;
        Some((self.viewer_selection(pane)?, mode == Mode::VisualLine))
    }

    /// True if `key` is vim's in `view`: in Insert, Esc alone; else every key that types or names
    /// a plain key (`j`, `$`, `enter`), and every key while a search is typed. A key with ⌘, ⌥,
    /// ⌃ or ⇧ named is not: shortcuts, ⌃ scrolls and ⇧ selections keep theirs.
    pub(super) fn vim_takes(view: &Viewer, key: &str) -> bool {
        let Some(vim) = &view.vim else { return false };
        let modified = ["cmd-", "alt-", "ctrl-", "shift-"].iter().any(|m| key.contains(m));
        let typed = vim.search().is_some() || vim.pending().is_some();
        match vim.mode {
            Mode::Insert | Mode::Replace => key == "escape",
            // Esc with nothing to end is the viewer's (its marked lines) or the toast's.
            Mode::Normal if key == "escape" => typed,
            // ⌘ shortcuts and pages stay the viewer's, mid-count or mid-search too.
            Mode::Normal if key == "ctrl-r" => true,
            _ if matches!(key, "ctrl-o" | "ctrl-i" | "ctrl-v" | "ctrl-a" | "ctrl-x") => true,
            _ => !modified && !matches!(key, "pageup" | "pagedown"),
        }
    }

    /// What Normal and Visual modes swallow: an editing key that is not a ⌘ shortcut (⌃W, ⌫ by
    /// a word). Only Insert edits by typing.
    pub(super) fn vim_blocks(view: &Viewer, key: &str) -> bool {
        view.vim.as_ref().is_some_and(|vim| !vim.mode.types())
            && caret::edit_key(key).is_some()
            && !key.starts_with("cmd-")
    }

    /// The selection a copy, cut or paste takes in viewer `id`: Visual's, both ends' characters in
    /// it (or its lines whole), else the caret's.
    pub(super) fn viewer_selection(&self, id: PaneId) -> Option<std::ops::Range<usize>> {
        let view = self.viewer(id)?;
        let caret = view.caret.as_ref()?;
        match view.vim.as_ref().map(|vim| vim.mode).filter(|mode| mode.visual()) {
            Some(mode) => Some(vim_edit::selected(&self.doc(id)?.buffer, caret.anchor, caret.head, mode)),
            None => Some(caret.selection()),
        }
    }

    /// Vim's key in viewer `id`. False: not vim's, for the editor's other keys.
    pub(super) fn vim_key(&mut self, id: PaneId, key: &str, effects: &mut Vec<Effect>) -> bool {
        let Some((view, _)) = self.view_doc(id) else { return false };
        if !Self::vim_takes(view, key) {
            return false;
        }
        let Some(vim) = view.vim.as_mut() else { return false };
        // Esc: Insert to Normal, back onto the character typed last; Visual to Normal.
        if key == "escape" && vim.search().is_none() && vim.pending().is_none() && vim.mode != Mode::Normal {
            let typed = self.typed_here(id);
            self.at_each(id, effects, |m, _, effects| {
                m.vim_typed_times(id, effects);
                m.vim_escape(id);
            });
            if typed {
                self.cursors_kept(id);
            }
            self.vim_typed_ends();
            return true;
        }
        // Where lines wrap, ↑ ↓ go by the rows shown, as in Insert; `j` `k` by lines.
        let command = match (!view.wraps.is_empty(), key) {
            (true, "up" | "down") => vim.press_row(key),
            _ => vim.press(key),
        };
        let command = self.block_lines(id, key, command, effects);
        self.vim_run(id, command, effects);
        true
    }

    /// Insert or Visual to Normal in viewer `id`.
    pub(super) fn vim_escape(&mut self, id: PaneId) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let (Some(was), Some(vim), buffer) = (&view.caret, view.vim.as_mut(), &doc.buffer) else { return };
        let head = match vim.mode {
            mode if mode.types() && was.head > buffer.line_start(buffer.line_of(was.head)) => {
                vim_edit::moved(buffer, was.head, None, vim_edit::Motion::Left, None).0
            }
            _ => was.head,
        };
        if vim.mode.types() {
            vim.places.typed = Some(place(buffer, was.head));
        }
        vim.mode = Mode::Normal;
        view.caret = Some(Caret::at(vim_edit::normal_at(buffer, head)));
        doc.after = None;
    }

    /// Viewer `id`'s caret is about to go to `head`, to Normal's keys: ⌃O comes back from there, `gi` to
    /// where it typed.
    pub(super) fn vim_goes(&mut self, id: PaneId, head: Option<usize>) {
        let Some((view, doc)) = self.view_doc(id) else { return };
        let (Some(was), Some(vim), Some(head)) = (&view.caret, view.vim.as_mut(), head) else { return };
        let [from, to] = [was.head, head].map(|at| place(&doc.buffer, at));
        if vim.mode.types() {
            vim.places.typed = Some(from);
        }
        if from != to {
            vim.places.jumped(from, to);
        }
        vim.mode = Mode::Normal;
    }

    /// Visual is over in viewer `id`, though an operator found nothing to do: at its start.
    pub(super) fn vim_visual_ends(&mut self, id: PaneId) {
        let Some(view) = self.viewers.get_mut(&id) else { return };
        if let (Some(caret), Some(vim)) = (view.caret.as_mut(), view.vim.as_mut().filter(|vim| vim.mode.visual())) {
            vim.mode = Mode::Normal;
            *caret = Caret::at(caret.anchor.min(caret.head));
        }
    }

    /// `command`, its `H`, `M` or `L` as the line on show there in viewer `id` (`12G`), its mark as where
    /// that is; none by that name: nothing to do.
    pub(super) fn vim_seen(&self, id: PaneId, mut command: Command) -> Command {
        if let Command::Move { motion, count } | Command::Operate { over: Over::Motion(motion), count, .. } =
            &mut command
            && let (Some(view), Some(doc)) = (self.viewer(id), self.doc(id))
        {
            match *motion {
                vim_edit::Motion::Seen(spot) => {
                    let last = vim_edit::last_line(&doc.buffer) as u32;
                    let line = view.seen(spot, *count, last, self.viewer_clear(id));
                    (*motion, *count) = (vim_edit::Motion::Bottom, Some(line + 1));
                }
                vim_edit::Motion::Mark { name, lines } => {
                    let Some(marked) = view.vim.as_ref().and_then(|vim| vim.places.marked(name)) else {
                        return Command::Unbound;
                    };
                    *motion =
                        vim_edit::Motion::At { at: vim_edit::normal_at(&doc.buffer, byte(&doc.buffer, marked)), lines };
                }
                _ => {}
            }
        }
        command
    }

    /// What vim's `command` does in viewer `id`.
    pub(super) fn vim_do(&mut self, id: PaneId, command: Command, effects: &mut Vec<Effect>) {
        let clear = self.viewer_clear(id);
        let command = match (self.vim_seen(id, command.clone()), command) {
            // Its mark went with what another cursor took: what this one takes was found before.
            (Command::Unbound, Command::Operate { op, over, count })
                if self.viewer(id).is_some_and(|view| view.cursors.taken.is_some()) =>
            {
                return self.vim_operate(id, op, &over, count, effects);
            }
            (seen, _) => seen,
        };
        let visual = self.viewer(id).and_then(|view| view.vim.as_ref()).is_some_and(|vim| vim.mode.visual());
        if !visual && matches!(command, Command::Jump { back: true, .. }) && self.language_return(false, effects) {
            return;
        }
        let Some((view, doc)) = self.view_doc(id) else { return };
        let aside = view.cursors.aside;
        let (Some(was), Some(vim)) = (view.caret.clone(), view.vim.as_mut()) else { return };
        let buffer = &doc.buffer;
        let visual = vim.mode.visual();
        // Where a jump goes: ⌃O and `''` come back from it.
        let jump = match &command {
            Command::Move { motion, count } | Command::Operate { over: Over::Motion(motion), count, .. }
                if motion.jumps() =>
            {
                let to = vim_edit::moved(buffer, was.head, None, *motion, *count).0;
                // `%` with no bracket goes nowhere, nor `}` past the last; `50%` on its line does.
                let fails = match motion {
                    vim_edit::Motion::Pair => count.is_none_or(|share| share > 100),
                    motion => matches!(motion, vim_edit::Motion::Paragraph { .. }),
                };
                (to != was.head || !fails).then_some(to)
            }
            Command::Search { text, whole, forward, count }
            | Command::Operate { over: Over::Search { text, whole, forward }, count, .. } => {
                vim_edit::find(buffer, was.head, text, *whole, *forward, *count)
            }
            _ => None,
        };
        if let Some(to) = jump.filter(|_| !aside) {
            vim.places.jumped(place(buffer, was.head), place(buffer, to));
        }
        let now = match command {
            Command::Pending | Command::Cleared | Command::Unbound | Command::Repeat { .. } => return,
            Command::Move { motion, count } => {
                let row = |by: i64| {
                    let (by, last) = (by * count.unwrap_or(1).max(1) as i64, vim_edit::last_line(buffer));
                    let to = view.wraps.stepped(buffer, was.head, was.goal, by, last);
                    to.map_or((was.head, was.goal), |(head, goal)| (vim_edit::normal_at(buffer, head), Some(goal)))
                };
                let (head, goal) = match motion {
                    vim_edit::Motion::RowDown => row(1),
                    vim_edit::Motion::RowUp => row(-1),
                    _ => vim_edit::moved(buffer, was.head, was.goal, motion, count),
                };
                Caret::span(if visual { was.anchor } else { head }, head, goal)
            }
            Command::Search { .. } => {
                let Some(head) = jump else {
                    effects.push(Effect::Notice { text: "Not found".into() });
                    return;
                };
                Caret::span(if visual { was.anchor } else { head }, head, None)
            }
            Command::Star { forward, count } => {
                let Some((word, whole)) = vim_edit::word_here(buffer, was.head) else { return };
                let text = &buffer.text()[word.clone()];
                vim.looked(text.to_string(), whole, forward);
                let found = vim_edit::find(buffer, word.start, text, whole, forward, count);
                let head = found.unwrap_or(word.start);
                if !aside {
                    vim.places.jumped(place(buffer, was.head), place(buffer, head));
                }
                Caret::span(if visual { was.anchor } else { head }, head, None)
            }
            Command::Place { spot, count } => {
                let now = match count {
                    Some(n) => {
                        let line = (n as usize).saturating_sub(1).min(vim_edit::last_line(buffer));
                        let head = vim_edit::normal_at(buffer, Caret::at(was.head).paged(buffer, line).head);
                        Caret::span(if visual { was.anchor } else { head }, head, None)
                    }
                    None => was,
                };
                // A wrapped line whole: its first row at the top, or its last at the bottom; taller than the
                // view, the caret's.
                let line = buffer.line_of(now.head);
                let first = view.insets.shown(line as u32);
                let row = match spot {
                    _ if view.wraps.more(line) >= view.page => view.caret_row(buffer, now.head),
                    vim_edit::Spot::Top => first,
                    vim_edit::Spot::Middle => view.caret_row(buffer, now.head),
                    vim_edit::Spot::Bottom => first.saturating_add(view.wraps.more(line)),
                };
                effects.extend(view.place(row, spot, clear).map(|top| Effect::ViewerScroll { pane: id, top }));
                now
            }
            Command::Visual(mode) => {
                // The same key again ends it; the other switches, its anchor kept.
                vim.mode = if vim.mode == mode { Mode::Normal } else { mode };
                match vim.mode {
                    Mode::Normal => Caret::at(was.head),
                    _ => Caret::span(if visual { was.anchor } else { was.head }, was.head, None),
                }
            }
            Command::Comment => {
                // Visual's end may be on the empty row after the last break: its last line then.
                let (line, rows) = (buffer.line_of(was.head) as u32, view.rows());
                let line = if visual { line.min(rows.saturating_sub(1)) } else { line };
                self.viewer_comment(id, line, effects);
                return;
            }
            Command::Crumbs => return self.crumbs_ask(id, effects),
            Command::Hover | Command::Definition | Command::References => {
                let key = match command {
                    Command::Hover => "cmd-y",
                    Command::Definition => "f12",
                    _ => "shift-f12",
                };
                if let Some(step) = self.language_key(key) {
                    self.language_step(step, effects);
                }
                return;
            }
            Command::Problem { delta } => {
                if self.language_key("f8").is_some() {
                    self.language_step(Step::Problem { delta }, effects);
                }
                return;
            }
            Command::CommentStep { forward, count } => {
                let step = self.comment_step(id, forward, count.unwrap_or(1));
                effects.extend(step);
                return;
            }
            Command::Fold(all) => {
                self.threads_fold(id, all);
                return;
            }
            Command::Select { object, around, count } => {
                let taken = vim_object::object(
                    buffer,
                    Some(was.anchor),
                    vim.mode == Mode::VisualLine,
                    was.head,
                    object,
                    around,
                    count,
                );
                let Some(taken) = taken.filter(|taken| !taken.region.range.is_empty()) else { return };
                let Region { range, lines } = taken.region;
                // `vi{` over lines of their own: those lines, so `d` leaves no empty one.
                let pair = matches!(object, vim_object::Object::Pair(..));
                let lines =
                    lines || pair && taken.exclusive && buffer.line_start(buffer.line_of(range.start)) == range.start;
                vim.mode = match vim.mode {
                    _ if lines => Mode::VisualLine,
                    Mode::VisualBlock => Mode::VisualBlock,
                    _ => Mode::Visual,
                };
                vim_edit::inclusive(buffer, &Caret::span(range.start, range.end, None))
            }
            Command::OtherEnd => Caret::span(was.head, was.anchor, None),
            Command::Mark(name) => {
                vim.places.mark(name, place(buffer, was.head));
                return;
            }
            // Not in Visual, as in vim.
            Command::Jump { .. } if visual => return,
            Command::Jump { back, count } => {
                let to = vim.places.jump(place(buffer, was.head), back, count.unwrap_or(1).max(1) as usize);
                let Some(to) = to else {
                    if back {
                        self.language_return(true, effects);
                    }
                    return;
                };
                Caret::at(vim_edit::normal_at(buffer, byte(buffer, to)))
            }
            Command::Reselect => {
                let Some(last) = vim.selected else { return };
                let [anchor, head] = last.ends.map(|end| vim_edit::normal_at(buffer, byte(buffer, end)));
                vim.mode = last.mode;
                Caret::span(anchor, head, last.goal)
            }
            Command::Operate { op, over, count } => {
                self.vim_operate(id, op, &over, count, effects);
                return;
            }
            Command::Put { before, count } => {
                self.vim_paste(id, before, count, effects);
                return;
            }
            Command::Small { small, count } => {
                self.vim_small(id, small, count, effects);
                return;
            }
            Command::Undo { redo, count } => {
                for _ in 0..count.unwrap_or(1).max(1) {
                    if !self.viewer_history(id, redo, true, effects) {
                        break;
                    }
                }
                return;
            }
            // `O` in Visual: not yet. `I`, `A`: `vim_visual_types`.
            Command::Insert { .. } if visual => return,
            Command::Insert { enter, .. } => {
                vim.mode = if enter == Enter::Over { Mode::Replace } else { Mode::Insert };
                vim.replaced.1.clear();
                let line = buffer.line_of(was.head);
                let (start, end) = (buffer.line_start(line), buffer.line_start(line) + buffer.line(line).len());
                let at = match enter {
                    Enter::Before | Enter::Over => was.head,
                    Enter::After => vim_edit::appends_at(buffer, was.head),
                    Enter::LineFirst => start + vim_edit::blanks(buffer.line(line)),
                    Enter::LineEnd => end,
                    Enter::Last => match vim.places.typed {
                        // The empty line after the text's last break is typed on too.
                        Some([line, _]) if line > vim_edit::last_line(buffer) => buffer.text().len(),
                        typed => typed.map_or(was.head, |typed| byte(buffer, typed)),
                    },
                    // A line opened under it, or over it, with its indent.
                    Enter::Below => {
                        let text = caret::newline(buffer, end);
                        self.change(id, end..end, &text, Run::Change, false, effects);
                        return;
                    }
                    Enter::Above => {
                        let all = buffer.line(line);
                        let indent = &all[..vim_edit::blanks(all)];
                        let text = format!("{indent}{}", caret::line_ending(buffer));
                        let at = start + indent.len();
                        self.change(id, start..start, &text, Run::Change, false, effects);
                        self.vim_put(id, Caret::at(at), effects);
                        self.change_goes_on(id);
                        return;
                    }
                };
                Caret::at(at)
            }
        };
        self.vim_put(id, now, effects);
        // One step until Esc, as vim's `u` takes it back.
        if self.viewer_mode(id).is_some_and(Mode::types) {
            self.change_starts(id);
        }
    }

    /// `r`, `~`, `J`, ⌃A or ⌃X in viewer `id`.
    fn vim_small(&mut self, id: PaneId, small: Small, count: Option<u32>, effects: &mut Vec<Effect>) {
        let mut selected = self.vim_selected(id, false).map(|region| region.range);
        let taken = self.viewers.get_mut(&id).and_then(|view| view.cursors.taken.take());
        let Some((caret, doc)) = self.viewer(id).and_then(|v| v.caret.as_ref()).zip(self.doc(id)) else { return };
        let (mut at, mut count) = (caret.head, count.unwrap_or(1));
        // With several cursors, found before any of them changed the text.
        match taken {
            Some(None) => return,
            Some(Some((span, _))) if selected.is_some() => selected = Some(span.selection()),
            // That number alone: another's change beside it may have joined them (`1-1`).
            Some(Some((span, _))) if let Small::Add { less } = small => {
                let within = span.selection();
                let changes = vim_change::add(&doc.buffer, within.clone(), within.start, count.max(1) as usize, less);
                return self.viewer_changes(id, changes.unwrap_or_default(), effects);
            }
            Some(Some((span, lines))) => {
                let [first, last] = span.lines(&doc.buffer);
                let text = doc.buffer.text().get(span.selection()).unwrap_or_default();
                count = if lines { last - first + 1 } else { text.graphemes(true).count() as u32 };
                at = span.anchor;
            }
            None => {}
        }
        if let Some(changes) = vim_change::small(&doc.buffer, at, small, count, selected) {
            self.viewer_changes(id, changes, effects);
        }
    }

    /// Visual's selection in viewer `id`, for an operator or `p`; `lines`: every line it touches.
    fn vim_selected(&self, id: PaneId, lines: bool) -> Option<Region> {
        let mode = self.viewer_mode(id).filter(|mode| mode.visual())?;
        let (range, buffer) = (self.viewer_selection(id)?, &self.doc(id)?.buffer);
        Some(match lines || mode == Mode::VisualLine {
            true => {
                let [from, to] = Caret::span(range.start, range.end, None).lines(buffer);
                vim_op::lines(buffer, from as usize, to as usize)
            }
            false => Region { range, lines: false },
        })
    }

    /// What `command` takes at viewer `id`'s caret, nothing changed: an operator, `~`, `J`, ⌃A or ⌃X; with
    /// `extent`, over as much text as Visual's was.
    pub(super) fn vim_takes_at(&mut self, id: PaneId, command: &Command, extent: Option<Extent>) -> Option<Region> {
        if let Some(extent) = extent {
            let was = (self.viewer(id)?.caret.clone(), self.viewer_mode(id)?);
            self.vim_select(id, extent);
            let region = self.vim_takes_at(id, command, None);
            let view = self.viewers.get_mut(&id)?;
            view.caret = was.0;
            view.vim.as_mut()?.mode = was.1;
            return region;
        }
        match command {
            Command::Operate { op, over, count } => self.vim_region(id, *op, over, *count),
            Command::Small { small, count } => {
                let selected = self.vim_selected(id, *small == Small::Join);
                let (caret, buffer) = (self.viewer(id)?.caret.as_ref()?, &self.doc(id)?.buffer);
                let count = count.unwrap_or(1);
                selected.or_else(|| match small {
                    Small::Join => {
                        let line = buffer.line_of(caret.head);
                        let last = line.saturating_add(count.max(2) as usize - 1).min(vim_edit::last_line(buffer));
                        Some(vim_op::lines(buffer, line, last.max(line)))
                    }
                    _ => {
                        let changes = vim_change::small(buffer, caret.head, *small, count, None)?;
                        let range = changes.edits.first()?.0.start..changes.edits.last()?.0.end;
                        Some(Region { range, lines: false })
                    }
                })
            }
            _ => None,
        }
    }

    /// What `op` takes in viewer `id`, widened as the text's edit widens it: `p` puts back all that went.
    pub(super) fn vim_region(&self, id: PaneId, op: Op, over: &Over, count: Option<u32>) -> Option<Region> {
        let (caret, buffer) = (self.viewer(id)?.caret.as_ref()?, &self.doc(id)?.buffer);
        let selected = match over {
            Over::Selection { lines } => self.vim_selected(id, *lines),
            _ => None,
        };
        let mut region = selected.or_else(|| vim_op::region(buffer, caret.head, op, over, count))?;
        region.range = buffer.snap(region.range.start)..buffer.snap_up(region.range.end);
        Some(region)
    }

    /// `d`, `c` or `y` in viewer `id`: what it takes is kept for `p`; `y`'s is on the clipboard too.
    fn vim_operate(&mut self, id: PaneId, op: Op, over: &Over, count: Option<u32>, effects: &mut Vec<Effect>) {
        // With several cursors, found before any of them changed the text.
        let found = self.viewers.get_mut(&id).and_then(|view| view.cursors.taken.take());
        let region = match found {
            Some(taken) => taken.map(|(span, lines)| Region { range: span.selection(), lines }),
            None => self.vim_region(id, op, over, count),
        };
        let Some(region) = region else { return };
        let Some((view, doc)) = self.view_doc(id) else { return };
        let (Some(at), buffer) = (view.caret.as_ref().map(|c| c.head), &doc.buffer) else { return };
        if matches!(op, Op::Right | Op::Left) {
            let [from, to] = Caret::span(region.range.start, region.range.end, None).lines(buffer);
            let times = count.filter(|_| matches!(over, Over::Selection { .. })).unwrap_or(1) as usize;
            let most = crate::viewer::MAX_BYTES as usize;
            let changes = vim_change::shift(buffer, from as usize, to as usize, op == Op::Right, times, most);
            return self.vim_changes(id, changes, effects);
        }
        if matches!(op, Op::Lower | Op::Upper | Op::Swap) {
            let to = match over {
                // No further right than its first letter; of several lines, where it was.
                Over::Lines if count.unwrap_or(1) > 1 => at,
                Over::Lines => at.min(vim_edit::first_non_blank(buffer, buffer.line_of(at))),
                Over::Motion(motion) => {
                    let goal = view.caret.as_ref().and_then(|c| c.goal);
                    vim_edit::moved(buffer, at, goal, *motion, count).0.min(at)
                }
                Over::Search { text, whole, forward } => {
                    vim_edit::find(buffer, at, text, *whole, *forward, count).map_or(at, |to| to.min(at))
                }
                // Lines selected upward: where the caret is.
                Over::Selection { .. } if view.caret.as_ref().is_some_and(|c| c.head < c.anchor) => at,
                Over::Selection { .. } | Over::Object { .. } => region.range.start,
            };
            let changes = vim_change::case(buffer, region.range, op, to);
            return self.vim_changes(id, changes, effects);
        }
        let register = vim_op::taken(buffer, &region);
        if region.range.is_empty() && op != Op::Change {
            return;
        }
        let first = buffer.line_of(region.range.start);
        match op {
            Op::Right | Op::Left | Op::Lower | Op::Upper | Op::Swap => {}
            Op::Yank => {
                let to = match over {
                    Over::Motion(motion) => vim_edit::moved(buffer, at, None, *motion, count).0.min(at),
                    Over::Lines => at,
                    Over::Search { .. } | Over::Object { .. } | Over::Selection { .. } => region.range.start,
                };
                effects.push(Effect::Yanked { pane: id, text: register.text.clone() });
                if let Some(vim) = view.vim.as_mut() {
                    vim.mode = Mode::Normal;
                }
                self.vim_put(id, Caret::at(to), effects);
            }
            Op::Delete => {
                let gone = vim_op::deletion(buffer, &region);
                self.change(id, gone, "", Run::Alone, false, effects);
                if let Some(buffer) = self.viewer_buffer(id).filter(|_| region.lines) {
                    let line = first.min(vim_edit::last_line(buffer));
                    let at = Caret::at(vim_edit::first_non_blank(buffer, line));
                    self.vim_put(id, at, effects);
                }
            }
            Op::Change => {
                let gone = vim_op::changed(buffer, &region);
                match gone.is_empty() {
                    true => {
                        self.vim_put(id, Caret::at(gone.start), effects);
                        self.change_starts(id);
                    }
                    // What is typed next joins it: one `u` takes back both.
                    false => self.change(id, gone, "", Run::Change, false, effects),
                }
                if let Some(vim) = self.viewers.get_mut(&id).and_then(|view| view.vim.as_mut()) {
                    vim.mode = Mode::Insert;
                }
            }
        }
        if !register.text.is_empty() {
            self.took(register);
        }
    }

    /// `changes` made, or with none, the caret where they leave it.
    fn vim_changes(&mut self, id: PaneId, changes: vim_change::Changes, effects: &mut Vec<Effect>) {
        match changes.edits.is_empty() {
            true => self.vim_put(id, Caret::at(changes.caret), effects),
            false => self.viewer_changes(id, changes, effects),
        }
    }

    /// True if `command` turns case over some text in viewer `id`, though all of it may be so already.
    pub(super) fn vim_cases(&self, id: PaneId, command: &Command) -> bool {
        let Command::Operate { op: op @ (Op::Lower | Op::Upper | Op::Swap), over, count } =
            self.vim_seen(id, command.clone())
        else {
            return false;
        };
        let at = self.viewer(id).and_then(|view| view.caret.as_ref()).map(|c| c.head);
        let region = at.zip(self.doc(id)).and_then(|(at, doc)| vim_op::region(&doc.buffer, at, op, &over, count));
        matches!(over, Over::Selection { .. }) || region.is_some_and(|region| !region.range.is_empty())
    }

    /// `p` or `P` in viewer `id`: what was taken last. Over Visual's selection, `p` keeps what was
    /// there instead.
    fn vim_paste(&mut self, id: PaneId, before: bool, count: Option<u32>, effects: &mut Vec<Effect>) {
        let selected = self.vim_selected(id, false);
        let Some(doc) = self.doc(id) else { return };
        let Some(at) = self.viewer(id).and_then(|view| view.caret.as_ref()).map(|c| c.head) else { return };
        let most = crate::viewer::MAX_BYTES as usize;
        let put = vim_op::put(&doc.buffer, &self.register, at, before, count, selected.as_ref(), most);
        let Some(put) = put else { return };
        let was = selected.as_ref().filter(|_| !before).map(|region| vim_op::taken(&doc.buffer, region));
        let came = put.over.start..put.over.start + put.text.len();
        self.change(id, put.over, &put.text, Run::Alone, false, effects);
        // Over a selection, `gv` takes what came.
        if let Some((view, doc)) = self.view_doc(id).filter(|_| selected.is_some())
            && let Some(vim) = view.vim.as_mut()
        {
            vim.selects(&doc.buffer, &vim_edit::inclusive(&doc.buffer, &Caret::span(came.start, came.end, None)));
        }
        self.vim_put(id, Caret::at(put.caret), effects);
        if let Some(was) = was.filter(|was| !was.text.is_empty()) {
            self.took(was);
        }
    }

    /// `register` is what `p` puts, at every cursor.
    fn took(&mut self, register: vim_op::Register) {
        self.register = register;
        self.registers.clear();
    }

    /// Viewer `id`'s caret is `now`: what was typed of a count dropped, its line on show.
    pub(super) fn vim_put(&mut self, id: PaneId, now: Caret, effects: &mut Vec<Effect>) {
        let clear = self.viewer_clear(id);
        let Some((view, doc)) = self.view_doc(id) else { return };
        doc.after = None;
        (view.caret, view.pending) = (Some(now), Default::default());
        if let Some(top) = view.follow_caret(&doc.buffer, clear) {
            effects.push(Effect::ViewerScroll { pane: id, top });
        }
    }

    /// After every step: vim's keys in each view with a caret while `editor.vim` is on, and in every
    /// diff, which nothing is typed in; a new one in Normal. Out of Insert the caret is on a character; a selection made by ⇧, the pointer
    /// or ⌘A is Visual's.
    pub(super) fn settle_vim(&mut self) {
        let (on, buffers) = (self.vim, &self.buffers);
        for view in self.viewers.values_mut() {
            let buffer = view.file.as_ref().and_then(|file| buffers.get(file)).map(|doc| &doc.buffer);
            let (Some(caret), Some(buffer), true) = (view.caret.as_mut(), buffer, on || view.diff) else {
                view.vim = None;
                continue;
            };
            let vim = view.vim.get_or_insert_default();
            if vim.mode.types() {
                continue;
            }
            if vim.mode == Mode::Normal && caret.anchor != caret.head {
                vim.mode = Mode::Visual;
            }
            caret.head = vim_edit::normal_at(buffer, caret.head);
            if vim.mode == Mode::Normal {
                caret.anchor = caret.head;
                continue;
            }
            vim.selects(buffer, view.cursors.block.as_ref().map_or(caret, |block| &block.caret));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caret::Pointer;
    use crate::layout::Axis;
    use crate::model::{Action, Origin};
    use crate::viewer::Read;
    use std::sync::Arc;

    const PATH: &str = "/w/app/src/main.rs";
    const TEXT: &str = "fn main() {\n    let x = foo(1);\n    x\n}\n";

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
        m.update(
            Action::ViewerRead { pane: id, path: PATH.into(), read: Read::Shown { lines } }.sent_by(Origin::System),
        );
        m.update(
            Action::ViewerText { pane: id, path: PATH.into(), file: PATH.into(), text: Arc::from(text), stamp: None }
                .sent_by(Origin::System),
        );
        m.update(
            Action::ViewerScrolled { pane: id, top: 0, most: lines.saturating_sub(10), page: 12 }
                .sent_by(Origin::System),
        );
        (m, id)
    }

    fn keys(m: &mut Model, keys: &[&str]) -> Vec<Effect> {
        keys.iter().flat_map(|key| m.update(Action::ViewerKey { key: key.to_string() })).collect()
    }

    fn typed(m: &mut Model, text: &str) {
        let input = caret::Input::Type { text: text.into(), over: None, mark: false };
        m.update(Action::ViewerInput { input, at: 0 });
    }

    /// `key` pressed, or typed where that is text.
    fn pressed(m: &mut Model, id: PaneId, key: &str) {
        match m.viewer_mode(id) {
            Some(mode) if mode.types() && key.len() == 1 => typed(m, key),
            _ => drop(keys(m, &[key])),
        }
    }

    fn at(m: &Model, id: PaneId) -> (usize, usize) {
        let c = m.viewer(id).and_then(|v| v.caret.as_ref()).unwrap();
        (c.anchor, c.head)
    }

    fn text(m: &Model, id: PaneId) -> String {
        m.viewer_buffer(id).map(|b| b.text().to_string()).unwrap_or_default()
    }

    #[test]
    fn off_the_editor_is_modeless_and_letters_type() {
        let (mut m, id) = opened(TEXT, false);
        assert_eq!((m.viewer_mode(id), m.viewer_takes("j"), m.viewer_takes("escape")), (None, false, false));
        typed(&mut m, "j");
        assert_eq!(text(&m, id), format!("j{TEXT}"));
        let state = serde_json::to_value(m.viewer(id)).unwrap();
        assert!(state.get("vim").is_none(), "{state}");
    }

    #[test]
    fn on_a_file_opens_in_normal_and_letters_move_not_type() {
        let (mut m, id) = opened(TEXT, true);
        assert_eq!(m.viewer_mode(id), Some(Mode::Normal));
        assert!(m.viewer_takes("j") && m.viewer_takes("$") && m.viewer_takes("enter"));
        assert!(!m.viewer_takes("cmd-p") && !m.viewer_takes("ctrl-tab"), "shortcuts stay theirs");
        assert!(!m.viewer_takes("escape"), "Esc with nothing typed is not vim's");
        typed(&mut m, "x");
        assert_eq!(text(&m, id), TEXT, "Normal types nothing");
        keys(&mut m, &["j", "w", "w"]);
        assert_eq!(at(&m, id).1, TEXT.find("x =").unwrap());
        keys(&mut m, &["$"]);
        assert_eq!(at(&m, id).1, TEXT.find(";").unwrap(), "on the last character, never the break");
        keys(&mut m, &["G", "k", "0"]);
        assert_eq!(at(&m, id).1, TEXT.find("    x\n").unwrap());
        // ⌃W and ⌫ edit nothing in Normal: ⌫ moves back.
        keys(&mut m, &["l", "l", "ctrl-w", "alt-backspace", "backspace"]);
        assert_eq!((text(&m, id), at(&m, id).1), (TEXT.to_string(), TEXT.find("    x\n").unwrap() + 1));
        let state = serde_json::to_value(m.viewer(id)).unwrap();
        assert_eq!(state["vim"], serde_json::json!({"mode": "normal", "operating": false, "searching": false}));
    }

    #[test]
    fn gm_comments_on_the_carets_line_or_visuals_and_bracket_n_goes_between() {
        let (mut m, id) = opened(TEXT, true);
        let comment = |m: &mut Model, words: &str| {
            assert!(
                matches!(m.inline_input, Some(crate::inline_input::InlineInput::Comment { .. })),
                "{words}: its field"
            );
            m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert(words.into()) });
            m.update(Action::InlineSubmit);
        };
        keys(&mut m, &["j", "V", "j", "g", "m"]);
        assert_eq!(m.viewer_mode(id), Some(Mode::Normal), "Visual ends as it takes its lines");
        comment(&mut m, "why");
        assert!(m.thread_takes(id, "r"), "kept, `r` answers it");
        assert_eq!(m.viewer_buffer(id).map(|b| b.line_of(at(&m, id).1)), Some(2), "the caret where it was");
        keys(&mut m, &["G", "g", "m"]);
        comment(&mut m, "ok");
        let rows: Vec<_> = m.viewer_comments(id).iter().map(|c| (c.rows, c.said[0].clone())).collect();
        assert_eq!(rows, [([1, 2], "why".to_string()), ([3, 3], "ok".to_string())]);
        // The caret goes to each comment's first line; none further, it stays.
        let line = |m: &Model| m.viewer_buffer(id).map(|b| b.line_of(at(m, id).1));
        keys(&mut m, &["g", "g", "]", "n"]);
        assert_eq!((line(&m), at(&m, id).1), (Some(1), TEXT.find("let").unwrap()));
        keys(&mut m, &["]", "n"]);
        assert_eq!(line(&m), Some(3));
        keys(&mut m, &["]", "n"]);
        assert_eq!(line(&m), Some(3));
        keys(&mut m, &["[", "n"]);
        assert_eq!((line(&m), m.viewer(id).and_then(|v| v.select)), (Some(1), None));
        // A count goes that many on, or to the last.
        keys(&mut m, &["g", "g", "2", "]", "n"]);
        assert_eq!(line(&m), Some(3));
        keys(&mut m, &["9", "[", "n"]);
        assert_eq!(line(&m), Some(1));
        // `gm` on it writes it again.
        keys(&mut m, &["g", "m"]);
        comment(&mut m, "!");
        assert_eq!(m.viewer_comments(id).len(), 2);
    }

    #[test]
    fn gm_takes_visuals_lines_to_the_files_end_and_bracket_n_keeps_the_caret_on_show() {
        let long: String = (0..60).map(|n| format!("line {n}\n")).collect();
        let (mut m, id) = opened(&long, true);
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 50, page: 10 }.sent_by(Origin::System));
        let kept = |m: &mut Model| {
            m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("why".into()) });
            m.update(Action::InlineSubmit);
        };
        // A comment on more lines than the view has.
        keys(&mut m, &["2", "1", "G", "V", "2", "0", "j", "g", "m"]);
        kept(&mut m);
        for from in ["gg", "G"] {
            keys(&mut m, if from == "gg" { &["g", "g", "]", "n"] } else { &["G", "[", "n"] });
            assert_eq!(m.viewers[&id].top, 19, "from {from}: line 20 a row clear of the edge");
        }
        keys(&mut m, &["5", "5", "G", "V", "cmd-down", "g", "m"]);
        assert!(m.inline_input.is_some(), "the caret on the empty row after the last break");
        kept(&mut m);
        assert_eq!(m.viewer_comments(id).last().map(|c| c.rows), Some([54, 59]));
    }

    #[test]
    fn i_a_and_o_type_and_esc_steps_back_onto_the_last_character() {
        let (mut m, id) = opened(TEXT, true);
        keys(&mut m, &["A"]);
        assert_eq!((m.viewer_mode(id), at(&m, id).1), (Some(Mode::Insert), 11));
        assert!(m.viewer_takes("escape") && !m.viewer_takes("j"), "Insert: letters type");
        typed(&mut m, " //");
        keys(&mut m, &["escape"]);
        assert_eq!((m.viewer_mode(id), at(&m, id).1), (Some(Mode::Normal), 13), "on the last `/`");
        // `o`: a line under it, its indent kept; `O` over it.
        keys(&mut m, &["j", "o"]);
        typed(&mut m, "y");
        assert!(text(&m, id).contains("foo(1);\n    y\n    x"), "{:?}", text(&m, id));
        keys(&mut m, &["escape", "O"]);
        typed(&mut m, "z");
        assert!(text(&m, id).contains("foo(1);\n    z\n    y\n"), "{:?}", text(&m, id));
        // ⌘Z still undoes from Normal, and the caret stays on a character.
        keys(&mut m, &["escape", "cmd-z"]);
        assert_eq!(m.viewer_mode(id), Some(Mode::Normal));
        let (_, head) = at(&m, id);
        assert_eq!(vim_edit::normal_at(m.viewer_buffer(id).unwrap(), head), head);
        // `i` at a line's start, Esc: it stays there; `a` past its last character.
        keys(&mut m, &["g", "g", "0", "i", "escape"]);
        assert_eq!(at(&m, id).1, 0);
        keys(&mut m, &["$", "a"]);
        assert_eq!(at(&m, id).1, TEXT.find('\n').unwrap() + 3, "after ` //`");
    }

    #[test]
    fn visual_selects_both_ends_and_copies_them_and_v_line_whole_lines() {
        let (mut m, id) = opened(TEXT, true);
        keys(&mut m, &["w", "v", "e"]);
        assert_eq!(m.viewer_mode(id), Some(Mode::Visual));
        assert_eq!(m.viewer_copy(), Some((id, "main".into())));
        // Backwards: the anchor's character stays in.
        keys(&mut m, &["b", "b"]);
        assert_eq!(m.viewer_copy(), Some((id, "fn m".into())));
        keys(&mut m, &["V", "j"]);
        assert_eq!((m.viewer_mode(id), m.viewer_copy()), (Some(Mode::VisualLine), Some((id, TEXT[..32].into()))));
        keys(&mut m, &["escape"]);
        assert_eq!((m.viewer_mode(id), m.viewer_copy()), (Some(Mode::Normal), None));
        // ⇧→ or a drag selects into Visual; a click ends it.
        keys(&mut m, &["shift-right"]);
        assert_eq!(m.viewer_mode(id), Some(Mode::Visual));
        m.update(Action::ViewerPoint {
            pane: id,
            line: 0,
            column: 1,
            pointer: Pointer::Down { clicks: 1, shift: false },
        });
        assert_eq!(m.viewer_mode(id), Some(Mode::Normal));
        // ⌘X cuts Visual's selection and ends it.
        keys(&mut m, &["v", "l", "cmd-x"]);
        assert_eq!((text(&m, id), m.viewer_mode(id)), (format!("f{}", &TEXT[3..]), Some(Mode::Normal)));
    }

    /// A selection made as in any editor (a double click, a drag, ⇧→, ⌘A) is Visual's with the
    /// same characters: copy, cut and ⌘⌫ take what was selected, no more.
    #[test]
    fn a_pointer_or_shift_selection_is_visual_with_the_same_characters() {
        let (mut m, id) = opened(TEXT, true);
        let down = |clicks| Pointer::Down { clicks, shift: false };
        m.update(Action::ViewerPoint { pane: id, line: 0, column: 4, pointer: down(2) });
        assert_eq!((m.viewer_mode(id), m.viewer_copy()), (Some(Mode::Visual), Some((id, "main".into()))));
        m.update(Action::ViewerPoint { pane: id, line: 0, column: 0, pointer: down(1) });
        for column in [1, 2] {
            m.update(Action::ViewerPoint { pane: id, line: 0, column, pointer: Pointer::Drag });
        }
        m.update(Action::ViewerPoint { pane: id, line: 0, column: 2, pointer: Pointer::Up });
        assert_eq!(m.viewer_copy(), Some((id, "fn".into())));
        keys(&mut m, &["escape", "0", "shift-right"]);
        assert_eq!((m.viewer_mode(id), m.viewer_copy()), (Some(Mode::Visual), Some((id, "f".into()))));
        keys(&mut m, &["escape", "cmd-a"]);
        assert_eq!(m.viewer_copy(), Some((id, TEXT.into())));
        keys(&mut m, &["escape", "g", "g", "w", "v", "e", "cmd-backspace"]);
        assert_eq!(text(&m, id), TEXT.replacen("main", "", 1));
    }

    /// ⌘ shortcuts and pages are the viewer's mid-count and mid-search; paging in Visual grows it.
    #[test]
    fn shortcuts_and_pages_pass_through_a_count_a_search_and_visual() {
        let lines: String = (0..60).map(|n| format!("line {n}\n")).collect();
        let (mut m, id) = opened(&lines, true);
        keys(&mut m, &["i"]);
        typed(&mut m, "x");
        keys(&mut m, &["escape", "/", "l"]);
        let saves = keys(&mut m, &["cmd-s"]).into_iter().filter(|e| matches!(e, Effect::SaveFile { .. })).count();
        assert_eq!((saves, m.viewer_search(id).as_deref()), (1, Some("/l")));
        keys(&mut m, &["escape", "3", "cmd-z"]);
        assert_eq!(text(&m, id), lines);
        let pages = keys(&mut m, &["escape", "pagedown"]);
        assert!(pages.iter().any(|e| matches!(e, Effect::ViewerScroll { .. })), "{pages:?}");
        keys(&mut m, &["g", "g", "V", "ctrl-d"]);
        let (anchor, head) = at(&m, id);
        assert_eq!((m.viewer_mode(id), anchor), (Some(Mode::VisualLine), 0));
        assert!(head > lines.find("line 5").unwrap(), "{head}");
    }

    #[test]
    fn search_goes_to_the_next_match_wraps_and_n_repeats() {
        let (mut m, id) = opened(TEXT, true);
        keys(&mut m, &["/", "x"]);
        assert_eq!((m.viewer_search(id).as_deref(), m.viewer_mode(id)), (Some("/x"), Some(Mode::Normal)));
        keys(&mut m, &["enter"]);
        let (first, second) = (TEXT.find('x').unwrap(), TEXT.rfind('x').unwrap());
        assert_eq!(at(&m, id).1, first);
        keys(&mut m, &["n"]);
        assert_eq!(at(&m, id).1, second);
        keys(&mut m, &["n"]);
        assert_eq!(at(&m, id).1, first, "wrapped");
        keys(&mut m, &["N"]);
        assert_eq!(at(&m, id).1, second);
        let missing = keys(&mut m, &["?", "q", "q", "enter"]);
        assert!(missing.contains(&Effect::Notice { text: "Not found".into() }));
        assert_eq!(at(&m, id).1, second, "not found: stays");
    }

    #[test]
    fn counts_and_jumps_keep_the_caret_on_show() {
        let long: String = (0..200).map(|n| format!("line {n}\n")).collect();
        let (mut m, id) = opened(&long, true);
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 190, page: 12 }.sent_by(Origin::System));
        let line = |m: &Model| m.viewer_buffer(id).unwrap().line_of(at(m, id).1);
        let effects = keys(&mut m, &["5", "0", "G"]);
        assert_eq!(line(&m), 49);
        // A row clear of the edge (`viewer_clear`).
        assert!(effects.contains(&Effect::ViewerScroll { pane: id, top: 39 }), "{effects:?}");
        keys(&mut m, &["G"]);
        assert_eq!((line(&m), m.viewer(id).map(|v| v.top)), (199, Some(189)));
        keys(&mut m, &["1", "2", "g", "g"]);
        assert_eq!(line(&m), 11);
        keys(&mut m, &["3", "k"]);
        assert_eq!(line(&m), 8);
        keys(&mut m, &["g", "g"]);
        assert_eq!((line(&m), m.viewer(id).map(|v| v.top)), (0, Some(0)));
        assert_eq!(m.viewer_pending(), None);
        keys(&mut m, &["4"]);
        assert_eq!(m.viewer_pending().as_deref(), Some("4"));
    }

    #[test]
    fn only_the_user_presses_vims_keys_and_the_setting_off_ends_them() {
        let (mut m, id) = opened(TEXT, true);
        for key in ["j", "i", "o", "v", "/"] {
            let action = Action::ViewerKey { key: key.into() };
            assert_eq!(m.refusal(&action, Origin::Socket), Some(super::super::editing::USERS_ALONE), "{key}");
        }
        assert_eq!(m.refusal(&Action::ViewerKey { key: "cmd-down".into() }, Origin::Socket), None);
        m.update(Action::SettingsRead { text: "{}".into(), written: false }.sent_by(Origin::System));
        assert_eq!(m.viewer_mode(id), None);
        assert_eq!(m.refusal(&Action::ViewerKey { key: "j".into() }, Origin::Socket), None);
    }

    /// `text` with the caret where `|` is, `keys` pressed (`Z` typed in Insert): the text again,
    /// `|` at the caret.
    fn after(text_: &str, press: &str) -> (String, Model) {
        let start = text_.find('|').unwrap();
        let (mut m, id) = opened(&text_.replacen('|', "", 1), true);
        m.viewers.get_mut(&id).unwrap().caret = Some(Caret::at(start));
        press.split(' ').for_each(|key| pressed(&mut m, id, key));
        let mut now = text(&m, id);
        now.insert(at(&m, id).1, '|');
        (now, m)
    }

    /// Each as `/usr/bin/vim -u NONE` (`autoindent`, as `o` here) leaves it.
    #[test]
    fn operators_take_what_vims_do() {
        for (from, pressed, to) in [
            ("a |b c\nd\n", "d w", "a |c\nd\n"),
            // The last word on a line: never the next line's.
            ("a |b\n  c\n", "d w", "a| \n  c\n"),
            ("a\n|\n  b\n", "d w", "a\n  |b\n"),
            ("|a b c d e\n", "2 d 2 w", "|e\n"),
            // `cw` is `ce`, and keeps to a word's last character.
            ("|ab  c\n", "c w Z escape", "|Z  c\n"),
            ("a|b  c\n", "c w Z escape", "a|Z  c\n"),
            ("a|  c\n", "c w Z escape", "a|Zc\n"),
            ("f|(a, b)\n", "d %", "|f\n"),
            ("x|a, b\n", "d t ,", "x|, b\n"),
            ("x|a, b\n", "d f ,", "x| b\n"),
            ("a, |b\n", "d F ,", "a|b\n"),
            ("x|a, b\n", "d f z", "x|a, b\n"),
            ("a|b\nc\n", "D", "|a\nc\n"),
            ("  a|b\nc\nd\n", "d d", "|c\nd\n"),
            ("a\n  b|c\n", "d d", "|a\n"),
            ("a\nb|c", "d d", "|a"),
            ("|a\nb\n", "3 d d", "|"),
            ("a\n|b\n", "2 d d", "a\n|b\n"),
            ("a\n|b\nc\n", "d k", "|c\n"),
            ("a\n|b\nc\n", "d G", "|a\n"),
            ("|a\nb\n\nc\n", "d }", "|\nc\n"),
            ("  a|b\nc\n", "c c Z escape", "  |Z\nc\n"),
            ("a|b\n", "s Z escape", "a|Z\n"),
            ("|abc\n", "2 x", "|c\n"),
            ("ab|c\n", "X", "a|c\n"),
            ("|a x\nb x\n", "d / x enter", "|x\nb x\n"),
            // Put: after the caret or before it, lines on their own.
            ("|abc\n", "x p", "b|ac\n"),
            ("|a\nb\n", "d d p", "b\n|a\n"),
            ("  |a\nb", "y y 2 p", "  a\n  |a\n  a\nb"),
            ("a\n|b", "y y p", "a\nb\n|b"),
            ("|a b\n", "y w P", "a| a b\n"),
            // Visual: both ends in it; `p` in its place, what was there kept.
            ("|abc d\n", "v e d", "| d\n"),
            ("|a\nb\nc\n", "V j d", "|c\n"),
            ("|abc\n", "v l y v p", "a|bbc\n"),
            ("|ab cd\n", "y w w v e p 0 P", "c|dab ab \n"),
            ("a|bcd\n", "v l o h d", "|d\n"),
            ("|a\nb\n", "y y j v p", "a\n\n|a\n\n"),
            ("|a\n\n", "d }", "|\n"),
            ("a|b\nc\n", "d 1 5 0 %", "a|b\nc\n"),
            ("|a\r\nb", "G d d p", "a\r\n|b"),
            ("\u{600}(a|)b\n", "d % P", "\u{600}(a|)b\n"),
            ("|abc\r\n", "d d p", "\r\n|abc\r\n"),
            // No such object yet: nothing done, never its last letter's command.
            ("|a b\n", "y w d a s v i t escape", "|a b\n"),
            ("a|bc\r\nd\r\n", "Y p", "abc\r\n|abc\r\nd\r\n"),
        ] {
            assert_eq!(after(from, pressed).0, to, "{from:?} {pressed}");
        }
    }

    /// As `/usr/bin/vim` 9.1 leaves each.
    #[test]
    fn text_objects_are_what_vims_are() {
        for (from, pressed, to) in [
            ("a b|c d\n", "c i w Z escape", "a |Z d\n"),
            ("a b|c d\n", "d a w", "a |d\n"),
            // The last word: the blanks before it.
            ("a b|c\n", "d a w", "|a\n"),
            ("a |b.c d\n", "d i W", "a | d\n"),
            ("a| b c\n", "2 d a w", "|a\n"),
            ("f(a, |g(b))\n", "d i (", "f(|)\n"),
            ("f(a, g(|b))\n", "2 d i b", "f(|)\n"),
            ("f(a, g(|b))\n", "d a )", "f(a, g|)\n"),
            // Outside any: the next.
            ("|f(a)\n", "c i ( Z escape", "f(|Z)\n"),
            ("|a\n", "d i (", "|a\n"),
            ("f {\n  |a\n  b\n}\n", "d i {", "f {\n|}\n"),
            ("f {\n  |a\n  b\n}\n", "v i { d", "f {\n|}\n"),
            ("f {\n  |a\n}\n", "d a B", "f| \n"),
            ("a[|1] <b>\n", "d i [ f < d i >", "a[] <|>\n"),
            ("x = \"a |b\" + c\n", "d i \"", "x = \"|\" + c\n"),
            ("x = \"a |b\" + c\n", "d a \"", "x = |+ c\n"),
            ("|x = 'a\\'b'\n", "d i '", "x = '|'\n"),
            ("{|é}\n", "d i {", "{|}\n"),
            ("\"\u{301}|x\"\n", "d i \"", "\"\u{301}|\"\n"),
            ("f(\n  |x\n  )\n", "d i (", "f(\n  |)\n"),
            ("x = |\"\"\n", "v i \" d", "x =| \n"),
            ("x = \"a|b\" c\n", "v i \" i \" d", "x = | c\n"),
            ("x = \"a|b\" \"cd\" c\n", "v a \" a \" d", "x = |c\n"),
            // Of characters, though it ends on an empty line.
            ("|foo\n\nbar baz\n", "v 2 i w e d", "| baz\n"),
            ("a\n|b\n\nc\n", "d a p", "|c\n"),
            ("a\n|b\n\nc\n", "d i p", "|\nc\n"),
            ("|a\n\nb\n\nc\n", "v i p i p d", "|b\n\nc\n"),
            ("a |bc de\n", "v i w a w d", "a| \n"),
            ("f(a, g(b|c))\n", "v i ( i ( d", "f(|)\n"),
        ] {
            assert_eq!(after(from, pressed).0, to, "{from:?} {pressed}");
        }
        // Its time grows with the line, not with its square.
        let (mut m, id) = opened(&format!("{}{{x}}\n", " ".repeat(1 << 18)), true);
        let start = std::time::Instant::now();
        keys(&mut m, &["d", "i", "{", "d", "i", "w", "d", "a", "p"]);
        assert!(start.elapsed().as_secs() < 5);
        assert!(text(&m, id).trim().is_empty(), "the brackets gone, the blanks left");
        let (mut m, id) = opened("a b\n", true);
        keys(&mut m, &["2", "d", "i"]);
        assert_eq!(m.viewer_pending().as_deref(), Some("2di"));
        keys(&mut m, &["escape", "x"]);
        assert_eq!(text(&m, id), " b\n");
    }

    /// As `/usr/bin/vim` 9.1 leaves each (`sw=4 et ai`).
    #[test]
    fn small_changes_and_dot_are_vims() {
        for (from, pressed, to) in [
            ("a|bc\n", "r z", "a|zc\n"),
            ("a|bcd\n", "2 r z", "az|zd\n"),
            ("a|b\n", "3 r z", "a|b\n"),
            ("  a|bc\n", "r enter", "  a\n  |c\n"),
            ("|abc\ndef\n", "v j r z", "|zzz\nzef\n"),
            ("|aBc\n", "2 ~", "Ab|c\n"),
            ("a|b\ncd\n", "V j ~", "|AB\nCD\n"),
            ("|a\n  b\nc\n", "J", "a| b\nc\n"),
            ("|a\n\n  b\nc\n", "3 J", "a| b\nc\n"),
            ("|f(\n  )\n", "J", "f(|)\n"),
            ("a\n|b\n", "J", "a\n|b\n"),
            ("|a\nb\nc\n", "V j j J", "a b| c\n"),
            ("|a\n\n    b\n", "> G", "    |a\n\n        b\n"),
            ("        |a\n    b\n", "< j", "    |a\nb\n"),
            ("|a\nb\n    c\n", "2 > >", "    |a\n    b\n    c\n"),
            ("|a\n    b\n", "V 2 >", "        |a\n    b\n"),
            // Again, where the caret is; a count in place of its own.
            ("|a b c d\n", "d w .", "|c d\n"),
            ("|a b c d e f\n", "2 d w 3 .", "|f\n"),
            ("|abcdef\n", "3 x .", "|\n"),
            ("|a b\n", "c w X Y escape w .", "XY X|Y\n"),
            ("|a\nb\n", "A x y escape j .", "axy\nbx|y\n"),
            ("|a\nb\n", "o x escape .", "a\nx\n|x\nb\n"),
            ("|a(b) c(d)\n", "c i ( Z escape f ( .", "a(Z) c(|Z)\n"),
            ("|abcdef\n", "v l d .", "|ef\n"),
            ("|a\nb\nc\nd\ne\n", "V j d .", "|e\n"),
            ("|abc\n", "x p .", "ba|ac\n"),
            ("|a\n    b\n", "> > j .", "    a\n        |b\n"),
            ("|a\nb\nc\nd\n    e\n", "V j > j j .", "    a\n    b\n    |c\n    d\n    e\n"),
            // `3.` over an insert: three times, and so from then on.
            ("|a\n", "i x y escape 3 .", "xxyxyx|yya\n"),
            // Nothing to do still ends Visual, at its start.
            ("a\n|b\nc\n", "V j < x", "a\n|\nc\n"),
            ("a\n|bc\n", "V J x", "a\n|c\n"),
            ("|a\n\nb\n", "j v r x j x", "a\n\n|\n"),
            // `$` in Visual: to the end, however long.
            ("a|b\nabcdef\n", "v $ d j 0 .", "a\n|\n"),
            // A count that did nothing is not kept.
            ("|a b c d e\n", "d w 9 d f z .", "|c d e\n"),
            ("|abc abc abc\nabc\n", "2 r x j 9 . k w .", "xxc x|xc abc\nabc\n"),
            // A `y` or a motion is no change.
            ("|a b c\n", "d w y y .", "|c\n"),
        ] {
            assert_eq!(after(from, pressed).0, to, "{from:?} {pressed}");
        }
    }

    /// As `/usr/bin/vim` 9.1 leaves each (`nrformats=bin,hex`).
    #[test]
    fn ctrl_a_and_ctrl_x_count_as_vims_do() {
        for (from, pressed, to) in [
            ("|a 5 b\n", "ctrl-a", "a |6 b\n"),
            ("a 5 |b 7\n", "ctrl-x", "a 5 b |6\n"),
            ("a|b 1\n", "3 ctrl-a", "ab |4\n"),
            ("12|34 5\n", "ctrl-a", "123|5 5\n"),
            ("1.|5\n", "ctrl-a", "1.|6\n"),
            ("|é 9\n", "ctrl-a", "é 1|0\n"),
            ("5 |a\n", "ctrl-a", "5 |a\n"),
            // Signs, and leading zeros.
            ("|0\n", "ctrl-x", "-|1\n"),
            ("|-1\n", "ctrl-a ctrl-a", "|1\n"),
            ("x-|1\n", "ctrl-a", "x|0\n"),
            ("|007\n", "ctrl-a", "00|8\n"),
            ("|007\n", "8 ctrl-x", "-00|1\n"),
            ("|100\n", "ctrl-x", "9|9\n"),
            // Hex and binary.
            ("0x|0f\n", "ctrl-a", "0x1|0\n"),
            ("|0x00ff\n", "ctrl-a", "0x010|0\n"),
            ("|0xaF\n", "ctrl-x", "0xA|E\n"),
            ("|0xFa\n", "ctrl-x", "0xf|9\n"),
            ("|0x0\n", "ctrl-x", "0xfffffffffffffff|f\n"),
            ("|-0x1\n", "ctrl-a", "-0x|2\n"),
            ("|0b101\n", "ctrl-a", "0b11|0\n"),
            ("0b10|2\n", "ctrl-a", "0b1|12\n"),
            ("|0X9\n", "ctrl-a", "0X|A\n"),
            ("10x1|f\n", "ctrl-x", "10x1|e\n"),
            ("10|x9\n", "ctrl-a", "10x|a\n"),
            ("1|0x9\n", "ctrl-a", "1|1x9\n"),
            ("10x zz |5\n", "ctrl-a", "10x zz |6\n"),
            ("10x|g 5\n", "ctrl-a", "10xg |6\n"),
            ("|0Xa9\n", "ctrl-a", "0Xa|a\n"),
            ("|0xG1\n", "ctrl-a", "|1xG1\n"),
            // What a digit is one character with stays.
            ("a |5\u{fe0f}\u{20e3} b\n", "ctrl-a", "a |6\u{fe0f}\u{20e3} b\n"),
            ("|\u{600}5\n", "ctrl-a", "|\u{600}6\n"),
            // Again, and back.
            ("|1 2 3\n", "ctrl-a w .", "2 |3 3\n"),
            ("|1\n", "5 ctrl-a . 2 .", "1|3\n"),
            ("|1\n", "ctrl-a u", "|1\n"),
            // Visual: each line's first, what is selected of it.
            ("|a 1 2\nb\nc 9 1\n", "V j j ctrl-a", "|a 2 2\nb\nc 10 1\n"),
            ("a| 1 2\nb 3\nc 9 1\n", "v j j ctrl-x", "a| 0 2\nb 2\nc 9 1\n"),
            ("|-5\n", "l v ctrl-a", "-|6\n"),
            ("|123\n", "v l ctrl-a", "|133\n"),
            ("|1\n1\n1\n", "V j ctrl-a j j .", "2\n2\n|2\n"),
            ("|1\n1\n1\n1\n", "V j 3 ctrl-a 3 G 2 .", "4\n4\n|4\n4\n"),
            // None of them: an operator's or `g`'s.
            ("|1\n", "d ctrl-a", "|1\n"),
            ("|1\n", "g ctrl-a", "|1\n"),
        ] {
            assert_eq!(after(from, pressed).0, to, "{from:?} {pressed}");
        }
        // More digits than it counts in: left alone.
        let long = format!("|{}\n", "9".repeat(60));
        assert_eq!(after(&long, "ctrl-a").0, long);
        // Typing, they are not vim's.
        let (mut m, _) = opened("1\n", true);
        keys(&mut m, &["i"]);
        assert!(!m.viewer_takes("ctrl-a") && !m.viewer_takes("ctrl-x"));
    }

    #[test]
    fn dot_types_what_the_keys_did_and_u_takes_it_back_whole() {
        let input = |text: &str, over, mark, at| Action::ViewerInput {
            input: crate::caret::Input::Type { text: text.into(), over, mark },
            at,
        };
        let (mut m, id) = opened("a\n  b\n", true);
        // Its own indent, ⌫ and a pause: as keys, not as text.
        keys(&mut m, &["A"]);
        m.update(input("xy", None, false, 0));
        keys(&mut m, &["backspace", "enter"]);
        m.update(input("z", None, false, 9000));
        keys(&mut m, &["escape", "G", "."]);
        assert_eq!(text(&m, id), "ax\nz\n  bx\n  z\n");
        keys(&mut m, &["u"]);
        assert_eq!(text(&m, id), "ax\nz\n  b\n");
        keys(&mut m, &["u"]);
        assert_eq!(text(&m, id), "a\n  b\n");
        // An input method's words once, as they were kept; an accent in its letter's place.
        keys(&mut m, &["g", "g", "I"]);
        m.update(input("n", None, true, 0));
        m.update(input("ni", None, true, 0));
        m.update(input("\u{4f60}e", None, false, 0));
        m.update(input("\u{e9}", Some([3, 4]), false, 0));
        keys(&mut m, &["escape", "j", "."]);
        assert_eq!(text(&m, id), "\u{4f60}\u{e9}a\n  \u{4f60}\u{e9}b\n");
        // The caret moved while typing: what came after alone.
        keys(&mut m, &["g", "g", "c", "c"]);
        m.update(input("one", None, false, 0));
        keys(&mut m, &["left"]);
        m.update(input("2", None, false, 0));
        keys(&mut m, &["escape", "."]);
        assert_eq!(text(&m, id), "on22e\n  \u{4f60}\u{e9}b\n");
        // Nothing done, nothing kept; nothing yet, nothing done.
        keys(&mut m, &["d", "f", "z", "."]);
        assert_eq!(text(&m, id), "on222e\n  \u{4f60}\u{e9}b\n");
        assert_eq!(after("|a\n", ".").0, "|a\n");
    }

    #[test]
    fn a_comment_stays_on_lines_moved_right() {
        let (mut m, id) = opened("a\nb\nc\n", true);
        keys(&mut m, &["j", "g", "m"]);
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("why".into()) });
        m.update(Action::InlineSubmit);
        keys(&mut m, &["escape", "g", "g", ">", "G"]);
        assert_eq!(m.viewer_comments(id).iter().map(|c| (c.rows, c.outdated)).collect::<Vec<_>>(), [([1, 1], false)]);
        // Many lines at once are quick too.
        let (mut m, id) = opened(&"x\n".repeat(200_000), true);
        let start = std::time::Instant::now();
        keys(&mut m, &[">", "G", "V", "G", "~", "g", "g", "V", "G", "J"]);
        assert!(start.elapsed().as_secs() < 20);
        assert_eq!(m.viewer_buffer(id).map(|b| b.lines()), Some(2));
    }

    #[test]
    fn many_lines_at_once_keep_their_comment_and_the_other_panes_caret() {
        let (mut m, id) = opened(&"a\n".repeat(300), true);
        keys(&mut m, &["1", "5", "0", "G", "g", "m"]);
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("why".into()) });
        m.update(Action::InlineSubmit);
        let on = |m: &Model| m.viewer_comments(id).iter().map(|c| (c.rows, c.outdated)).collect::<Vec<_>>();
        keys(&mut m, &["escape", "j", ">", "G"]);
        keys(&mut m, &["g", "g", ">", "G"]);
        assert_eq!(on(&m), [([149, 149], false)]);
        // `u`: on the first line it changed; the comment there and back.
        keys(&mut m, &["G", "u"]);
        assert_eq!((on(&m), at(&m, id)), (vec![([149, 149], false)], (0, 0)));
        keys(&mut m, &["G", "ctrl-r"]);
        assert_eq!((on(&m), at(&m, id).1), (vec![([149, 149], false)], 0));
    }

    #[test]
    fn an_indent_or_dot_past_what_a_file_may_be_does_nothing() {
        let (mut m, id) = opened(&"x\n".repeat(200_000), true);
        let start = std::time::Instant::now();
        keys(&mut m, &["V", "G", "9", "9", "9", "9", "9", ">"]);
        assert_eq!((m.viewer_dirty(id), m.viewer_mode(id), at(&m, id)), (false, Some(Mode::Normal), (0, 0)));
        keys(&mut m, &["o"]);
        typed(&mut m, &"y".repeat(1000));
        keys(&mut m, &["escape", "j"]);
        let (was, caret) = (text(&m, id), at(&m, id));
        keys(&mut m, &["9", "9", "9", "9", "9", "."]);
        assert!(text(&m, id) == was && at(&m, id) == caret);
        // That count is not kept.
        keys(&mut m, &["."]);
        assert_eq!(text(&m, id).len(), was.len() + 1001);
        keys(&mut m, &["u"]);
        assert!(text(&m, id) == was);
        assert!(start.elapsed().as_secs() < 20);
    }

    #[test]
    fn what_dot_types_starts_again_where_the_caret_moved() {
        let input = |text: &str, over, mark, at| Action::ViewerInput {
            input: crate::caret::Input::Type { text: text.into(), over, mark },
            at,
        };
        let unmark = Action::ViewerInput { input: crate::caret::Input::Unmark, at: 0 };
        // An input method's first word after a move; a pause: one step still.
        let (mut m, id) = opened("abc\n", true);
        keys(&mut m, &["i"]);
        m.update(input("one", None, false, 0));
        keys(&mut m, &["right"]);
        m.update(input("n", None, true, 0));
        m.update(input("\u{4f60}", None, true, 0));
        m.update(unmark.clone());
        m.update(input("z", None, false, 9000));
        keys(&mut m, &["escape", "$", "."]);
        assert_eq!(text(&m, id), "onea\u{4f60}zb\u{4f60}zc\n");
        keys(&mut m, &["u", "u"]);
        assert_eq!(text(&m, id), "oneabc\n");
        // An accent composed over its letter.
        let (mut m, id) = opened("a b\n", true);
        keys(&mut m, &["i"]);
        m.update(input("e", None, false, 0));
        m.update(input("\u{e9}", Some([0, 1]), true, 0));
        m.update(unmark);
        keys(&mut m, &["escape", "$", "."]);
        assert_eq!(text(&m, id), "\u{e9}a \u{e9}b\n");
        // A selection cut or deleted while typing is not typed again.
        for gone in ["cmd-x", "backspace"] {
            let (mut m, id) = opened("abc d\n", true);
            keys(&mut m, &["i"]);
            m.update(input("one", None, false, 0));
            keys(&mut m, &["shift-right", gone]);
            m.update(input("2", None, false, 0));
            keys(&mut m, &["escape", "$", "."]);
            assert_eq!(text(&m, id), "one2bc 2d\n", "{gone}");
        }
    }

    #[test]
    fn u_takes_back_an_operator_with_what_was_typed_and_y_is_on_the_clipboard() {
        assert_eq!(after("a |b c\n", "c w Z escape u").0, "a |b c\n");
        // ↵, ⌫, a pause: still its step.
        let (mut m, id) = opened("a b\n", true);
        keys(&mut m, &["c", "w"]);
        for (typed, at) in [("x", 0), ("y", 9000)] {
            m.update(Action::ViewerInput {
                input: crate::caret::Input::Type { text: typed.into(), over: None, mark: false },
                at,
            });
            keys(&mut m, &["enter", "backspace"]);
        }
        assert_eq!(text(&m, id), "xy b\n");
        keys(&mut m, &["escape", "u"]);
        assert_eq!(text(&m, id), "a b\n");
        // A double click after `d` is not `d`'s: the next `d` takes the word it selected.
        keys(&mut m, &["d"]);
        for pointer in [Pointer::Down { clicks: 2, shift: false }, Pointer::Up] {
            m.update(Action::ViewerPoint { pane: id, line: 0, column: 0, pointer });
        }
        keys(&mut m, &["d"]);
        assert_eq!(text(&m, id), " b\n");
        assert_eq!(after("|a b c\n", "d w d w 2 u").0, "|a b c\n");
        assert_eq!(after("|a b c\n", "d w d w u u ctrl-r").0, "|b c\n");
        let (mut m, id) = opened("a b\n", true);
        assert_eq!(keys(&mut m, &["d", "w"]).iter().find(|e| matches!(e, Effect::Yanked { .. })), None);
        assert!(keys(&mut m, &["y", "y"]).contains(&Effect::Yanked { pane: id, text: "b\n".into() }));
        assert_eq!((m.viewer_dirty(id), m.viewer_pending()), (true, None));
        // Waiting for what it is over; Esc, or a key that is no motion, drops it.
        keys(&mut m, &["2", "d", "3"]);
        assert_eq!(m.viewer_pending().as_deref(), Some("2d3"));
        keys(&mut m, &["escape", "d", "q", "d", "i"]);
        assert_eq!((text(&m, id).as_str(), m.viewer_mode(id)), ("b\n", Some(Mode::Normal)));
        // No more than a file the viewer opens.
        keys(&mut m, &["9", "9", "9", "9", "9", "9", "9", "p"]);
        assert!(text(&m, id).len() <= crate::viewer::MAX_BYTES as usize);
    }
    #[test]
    fn an_operator_leaves_the_comment_in_focus() {
        let (mut m, id) = opened("ab cd ef\n", true);
        keys(&mut m, &["g", "m"]);
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("why".into()) });
        m.update(Action::InlineSubmit);
        assert!(m.focused_thread(id).is_some());
        // The caret stays on its byte; the `x` after is the text's, not the thread's Close.
        keys(&mut m, &["d", "w", "x"]);
        assert_eq!((text(&m, id).as_str(), m.focused_thread(id).is_none()), ("d ef\n", true));
    }

    /// A file of 60 lines, 12 rows on show from row 20.
    fn long() -> (Model, PaneId) {
        let (mut m, id) = opened(&"  ab cd\n".repeat(60), true);
        m.update(Action::ViewerScrolled { pane: id, top: 20, most: 48, page: 12 }.sent_by(Origin::System));
        (m, id)
    }

    fn line(m: &Model, id: PaneId) -> usize {
        m.viewer_buffer(id).map_or(0, |b| b.line_of(at(m, id).1))
    }

    /// `H M L` go to a line on show, clear of the edges, so nothing scrolls; an operator takes lines to it.
    #[test]
    fn h_m_and_l_go_to_the_lines_on_show() {
        let (mut m, id) = long();
        for (typed, to) in [(&["H"][..], 21), (&["3", "H"], 22), (&["L"], 30), (&["3", "L"], 29), (&["M"], 25)] {
            assert_eq!((keys(&mut m, typed), line(&m, id)), (vec![], to), "{typed:?}");
        }
        assert_eq!(at(&m, id).1 % 8, 2, "at its first non-blank");
        keys(&mut m, &["d", "L"]);
        assert_eq!((m.viewer_buffer(id).map(|b| b.lines()), line(&m, id)), (Some(55), 25));
        // The whole text on show: its first line and its last.
        let (mut m, id) = opened(TEXT, true);
        for (key, to) in [("L", 3), ("H", 0), ("M", 1)] {
            keys(&mut m, &[key]);
            assert_eq!(line(&m, id), to, "{key}");
        }
    }

    /// `zt zz zb` scroll the caret's line there, the caret where it was; `30zt` goes to that line.
    #[test]
    fn zt_zz_and_zb_scroll_the_carets_line_there() {
        let (mut m, id) = long();
        keys(&mut m, &["M", "l"]);
        let was = at(&m, id);
        for (key, top) in [("t", 24), ("b", 15), ("z", 20)] {
            assert_eq!(keys(&mut m, &["z", key]), vec![Effect::ViewerScroll { pane: id, top }], "z{key}");
            assert_eq!(at(&m, id), was);
        }
        assert_eq!(keys(&mut m, &["z", "z"]), vec![], "there already");
        assert_eq!(keys(&mut m, &["3", "0", "z", "t"]), vec![Effect::ViewerScroll { pane: id, top: 28 }]);
        assert_eq!((line(&m, id), at(&m, id).1 % 8), (29, was.1 % 8), "its column kept");
        assert_eq!(keys(&mut m, &["6", "0", "z", "t"]), vec![Effect::ViewerScroll { pane: id, top: 48 }], "the end");
    }

    /// `*` and `#` go to the word's next place and the one before, as a word alone; `n` goes on.
    #[test]
    fn star_goes_to_the_next_place_the_word_is() {
        let all = "xs x + x\nfox x ==\nx ==\n";
        let (mut m, id) = opened(all, true);
        keys(&mut m, &["w", "*"]);
        assert_eq!(at(&m, id).1, 7);
        keys(&mut m, &["*"]);
        assert_eq!(at(&m, id).1, 13, "not `fox`'s");
        keys(&mut m, &["n"]);
        assert_eq!(at(&m, id).1, 18);
        keys(&mut m, &["#"]);
        assert_eq!(at(&m, id).1, 13);
        keys(&mut m, &["n"]);
        assert_eq!(at(&m, id).1, 7, "`n` goes `#`'s way");
        // No word left on the line: what is there.
        keys(&mut m, &["j", "$", "*"]);
        assert_eq!(at(&m, id).1, 20);
        keys(&mut m, &["d", "*"]);
        assert_eq!((text(&m, id), m.viewer_visual(id)), (all.to_string(), None), "no operator takes it");
    }

    /// ⌃D in a text all on show takes the caret half a page on; ⌃F to its end.
    #[test]
    fn a_page_moves_the_caret_where_the_view_cannot_go() {
        let (mut m, id) = opened(&"ab\n".repeat(11), true);
        for (key, to) in [("ctrl-d", 6), ("ctrl-u", 0), ("ctrl-f", 10), ("ctrl-b", 0)] {
            keys(&mut m, &[key]);
            assert_eq!(line(&m, id), to, "{key}");
        }
    }

    /// Down from the empty row after the last break (`o`, or a click): it stays there.
    #[test]
    fn a_page_down_never_moves_the_caret_up() {
        let (mut m, id) = opened("a\nb\n", true);
        keys(&mut m, &["i", "cmd-down"]);
        assert_eq!(line(&m, id), 2);
        keys(&mut m, &["pagedown"]);
        assert_eq!(line(&m, id), 2);
    }

    #[test]
    fn case_operators_take_motions_objects_lines_and_visual() {
        let (mut m, id) = opened("let Foo = bAr(one);\n  ab Cd\nß é\n", true);
        for (press, line, caret) in [
            ("w g U i w", "let FOO = bAr(one);", 4),
            ("u g ~ w", "let fOO = bAr(one);", 4),
            (".", "let Foo = bAr(one);", 4),
            ("$ h g U i (", "let Foo = bAr(ONE);", 14),
            ("g u u", "let foo = bar(one);", 0),
            ("g U g U", "LET FOO = BAR(ONE);", 0),
            ("v e u", "let FOO = BAR(ONE);", 0),
            ("v w U", "LET FOO = BAR(ONE);", 0),
        ] {
            keys(&mut m, &press.split(' ').collect::<Vec<_>>());
            assert_eq!((text(&m, id).lines().next(), at(&m, id).1), (Some(line), caret), "{press}");
        }
        // Two lines; what has no other case of one character is left. `p` still puts what `y` took.
        keys(&mut m, &["y", "l", "j", "2", "g", "U", "U"]);
        assert!(text(&m, id).ends_with("\n  AB CD\nß É\n"), "{}", text(&m, id));
        assert_eq!(m.register.text, "L");
        // All upper case already, it is still what `.` does.
        keys(&mut m, &["g", "g", "g", "u", "u", "j", "w", "g", "U", "i", "w", "g", "g", "."]);
        assert!(text(&m, id).starts_with("LET foo"), "{}", text(&m, id));
        // Lines selected down leave the caret at their start; a search, no further right than it was.
        keys(&mut m, &["$", "V", "U"]);
        assert_eq!(at(&m, id).1, 0);
        keys(&mut m, &["j", "$", "g", "u", "?", "F", "O", "O", "enter"]);
        assert_eq!((text(&m, id).lines().next(), at(&m, id).1), (Some("LET foo = bar(one);"), 4));
        // Another's `g` drops the operator.
        let was = text(&m, id);
        keys(&mut m, &["d", "g", "u"]);
        assert_eq!((text(&m, id), m.viewer_pending()), (was, None));
    }

    #[test]
    fn gv_selects_again_what_visual_last_did() {
        let (mut m, id) = opened("one two\nthree\nfour\n", true);
        keys(&mut m, &["g", "v"]);
        assert_eq!(m.viewer_mode(id), Some(Mode::Normal), "none yet");
        keys(&mut m, &["w", "v", "e", "escape", "g", "g", "g", "v"]);
        assert_eq!(m.viewer_visual(id), Some((4..7, false)));
        // A line put in over it: it moves with its text.
        keys(&mut m, &["escape", "O", "escape", "g", "v"]);
        assert_eq!(m.viewer_visual(id), Some((5..8, false)));
        keys(&mut m, &["escape", "j", "V", "j", "escape", "g", "g", "d", "d", "g", "v"]);
        assert_eq!(m.viewer_visual(id), Some((8..19, true)));
        keys(&mut m, &["g", "u", "g", "v", "d"]);
        assert_eq!(text(&m, id), "one two\n");
        keys(&mut m, &["g", "v"]);
        assert!(m.viewer_visual(id).is_some(), "its lines gone: the last left");
        // Undone, its lines are back, and it is on them; `p` over it: what came.
        keys(&mut m, &["escape", "u", "g", "v"]);
        assert_eq!(m.viewer_visual(id), Some((8..19, true)));
        keys(&mut m, &["y", "g", "g", "V", "p", "g", "v"]);
        assert_eq!((text(&m, id).as_str(), m.viewer_visual(id)), ("three\nfour\nthree\nfour\n", Some((0..11, true))));
    }

    #[test]
    fn jumps_marks_and_gi_go_back_to_where_the_caret_was() {
        let (mut m, id) = opened("one\n  two (a\n  b) c\nfour\nfive five\n", true);
        let go = |m: &mut Model, press: &str| {
            keys(m, &press.split(' ').collect::<Vec<_>>());
            let (at, text) = (at(m, id).1, text(m, id));
            let line = text[..at].matches('\n').count();
            [line, at - text[..at].rfind('\n').map_or(0, |n| n + 1)]
        };
        for (press, to) in [
            ("ctrl-o", [0, 0]),
            ("j w w", [1, 6]),
            ("%", [2, 3]),
            ("G", [4, 0]),
            ("ctrl-o", [2, 3]),
            ("ctrl-o", [1, 6]),
            ("ctrl-i", [2, 3]),
            ("ctrl-i", [4, 0]),
            ("ctrl-i", [4, 0]),
            ("2 ctrl-o", [1, 6]),
            // `''` its line, there and back; `*` is a jump too.
            ("G ' '", [1, 2]),
            ("` `", [4, 0]),
            ("w *", [4, 0]),
            ("` `", [4, 5]),
            // A mark: its place, its line; moved with a line put in over it.
            ("g g j $ m a G ` a", [1, 7]),
            ("G ' a", [1, 2]),
            ("g g O escape G ` a", [2, 7]),
            // None by that name.
            ("` b", [2, 7]),
            ("m A", [2, 7]),
        ] {
            assert_eq!(go(&mut m, press), to, "{press}");
        }
        assert_eq!(go(&mut m, "j j d ' a"), [2, 0]);
        assert_eq!(text(&m, id), "\none\nfive five\n");
        keys(&mut m, &["g", "g", "j", "A"]);
        typed(&mut m, "!");
        keys(&mut m, &["escape", "G", "g", "i"]);
        typed(&mut m, "?");
        assert_eq!(text(&m, id), "\none!?\nfive five\n");
        keys(&mut m, &["escape", "v", "ctrl-o"]);
        assert_eq!((m.viewer_mode(id), at(&m, id).0), (Some(Mode::Visual), at(&m, id).1), "not in Visual");
    }

    /// Each as vim 9.1 leaves it: the text, and the caret where `Z` is.
    #[test]
    fn marks_go_with_their_line_and_a_jump_is_one_that_moved() {
        let five = "one\ntwo\nthree\nfour\nfive\n";
        for (was, press, now) in [
            // Gone with its line; kept by a line emptied, written over or joined.
            (five, "3 G m a d d 5 G d ' a i Z", "one\ntwo\nfour\nZfive\n"),
            (five, "3 G m a D 5 G ' a i Z", "one\ntwo\nZ\nfour\nfive\n"),
            (five, "3 G m a c c X escape 5 G d ' a", "one\ntwo\n"),
            (five, "3 G A ! escape d d g g g i Z", "Zone\ntwo\nfour\nfive\n"),
            // Past its line's end now: its last character.
            ("hello world\n", "$ m a 0 x d ` a", "d\n"),
            ("abc\ndef\nghi\n", "2 G m a 1 G l d ` a", "a\ndef\nghi\n"),
            ("abc\ndef\nghi\n", "2 G m a 1 G d ` a", "def\nghi\n"),
            // `gi` again is `i`; on the empty line it typed last.
            (five, "A ! escape 3 G g i ? escape 4 G 0 .", "one!?\ntwo\nthree\n?four\nfive\n"),
            ("abc", "A enter escape g g g i Z", "abc\nZ"),
            (five, "j m ' 2 j ctrl-o i Z", "one\nZtwo\nthree\nfour\nfive\n"),
            ("a\nb\nc\nd\n", "2 G 5 0 % j ctrl-o i Z", "a\nZb\nc\nd\n"),
            ("a\n\nb\n\nc\n", "3 G 9 } ctrl-o i Z", "Za\n\nb\n\nc\n"),
        ] {
            let (mut m, id) = opened(was, true);
            press.split(' ').for_each(|key| pressed(&mut m, id, key));
            assert_eq!(text(&m, id), now, "{press}");
        }
    }

    #[test]
    fn a_place_gone_to_by_a_click_remembers_the_typing_and_the_column() {
        let (mut m, id) = opened("one\ntwo\nthree\nfour\n", true);
        keys(&mut m, &["3", "G", "A"]);
        typed(&mut m, "!");
        m.row_go(id, 0, &mut Vec::new());
        keys(&mut m, &["g", "i"]);
        typed(&mut m, "?");
        assert_eq!(text(&m, id), "one\ntwo\nthree!?\nfour\n");
        // On its own line too.
        keys(&mut m, &["escape", "g", "g", "$"]);
        m.row_go(id, 0, &mut Vec::new());
        assert_eq!(at(&m, id), (0, 0));
        keys(&mut m, &["ctrl-o"]);
        assert_eq!(at(&m, id), (2, 2));
    }

    /// Each as vim 9.1 leaves it, text and caret.
    #[test]
    fn counts_before_an_insert_and_replace_type_as_vim_does() {
        for (was, press, now, to) in [
            ("123456789", "R a b escape", "ab3456789", Some(1)),
            ("123456789", "3 R a b escape", "ababab789", Some(5)),
            ("123456789", "R a b escape l .", "abab56789", Some(3)),
            ("1234567890123456", "3 R a b escape l .", "abababababab3456", Some(11)),
            ("12", "l R a b c d escape", "1abcd", Some(4)),
            ("123456789", "l l R a b backspace escape", "12a456789", Some(2)),
            ("123456789", "l l R a b backspace backspace backspace escape", "123456789", Some(0)),
            ("123456789", "l l R a b backspace backspace backspace c escape", "1c3456789", Some(1)),
            ("12", "l R a b c backspace backspace escape", "1a", Some(1)),
            ("123456789", "l l R a b enter c d escape", "12ab\ncd789", Some(6)),
            ("123456789", "l l R a b enter c backspace backspace backspace escape", "12a456789", Some(2)),
            ("123456789", "R tab x escape", "\tx3456789", Some(1)),
            ("123456789", "3 R a b escape u", "123456789", Some(0)),
            ("12", "3 R a b escape", "ababab", Some(5)),
            ("123456", "2 R a enter escape", "a\na\n3456", Some(4)),
            ("123456789", "3 i a b escape", "ababab123456789", Some(5)),
            ("123456789", "3 i a b escape .", "ababaabababb123456789", Some(10)),
            ("123456789", "3 i a b escape 2 . .", "ababaabaababbb123456789", None),
            ("123", "3 o a b escape", "123\nab\nab\nab", Some(11)),
            ("123", "3 O a b escape", "ab\nab\nab\n123", Some(7)),
            ("123", "3 o escape", "123\n\n\n", Some(6)),
            ("123", "3 A a enter b escape", "123a\nba\nba\nb", None),
            ("123456789", "l l 3 i a b backspace backspace backspace c escape", "1c3456789", Some(1)),
            ("123456789", "6 l 3 i a backspace backspace escape", "123789", Some(2)),
            ("123", "3 O a b backspace escape", "a\na\na\n123", Some(4)),
            ("123456789", "4 R a backspace backspace b escape", "bbbb56789", Some(3)),
            ("123456789", "l l 3 i escape", "123456789", Some(1)),
            ("123", "A x escape 0 3 g i y escape", "123xyyy", Some(6)),
            ("123456789", "l l 3 i a b escape 0 g i Z escape", "12abababZ3456789", Some(8)),
            ("123456789", "3 i a b escape u", "123456789", Some(0)),
        ] {
            let (mut m, id) = opened(&format!("{was}\n"), true);
            press.split(' ').for_each(|key| pressed(&mut m, id, key));
            let is = (text(&m, id), at(&m, id).1);
            assert_eq!(is, (format!("{now}\n"), to.unwrap_or(is.1)), "{press}");
        }
        // By the file's indent, of four spaces.
        for (was, press, now) in [
            ("123456789", "3 R tab escape", "            456789"),
            ("    123456", "^ 2 R a enter escape", "    a\n    a\n    3456"),
        ] {
            let (mut m, id) = opened(&format!("{was}\nif\n    z\n"), true);
            press.split(' ').for_each(|key| pressed(&mut m, id, key));
            assert_eq!(text(&m, id), format!("{now}\nif\n    z\n"), "{press}");
        }
        // The other pane on it changes what was typed: Esc types that no more times.
        let (mut m, id) = opened("123\n", true);
        ["3", "i", "X"].into_iter().for_each(|key| pressed(&mut m, id, key));
        let open = Action::OpenFile {
            path: PATH.into(),
            axis: Axis::Right,
            beside: None,
            reuse: false,
            at: None,
            owner: None,
            tab: false,
        };
        m.update(open);
        let other = m.focused.unwrap();
        assert_ne!(other, id);
        for act in [
            Action::ViewerRead { pane: other, path: PATH.into(), read: Read::Shown { lines: 1 } },
            Action::ViewerText { pane: other, path: PATH.into(), file: PATH.into(), text: "123\n".into(), stamp: None },
        ] {
            m.update(act.sent_by(Origin::System));
        }
        assert_eq!(text(&m, other), "X123\n");
        keys(&mut m, &["v"]);
        m.update(Action::ViewerInput { input: caret::Input::Paste { text: "Y".into() }, at: 0 });
        m.update(Action::Focus { pane: id });
        keys(&mut m, &["escape"]);
        assert_eq!((text(&m, id).as_str(), m.viewer_mode(id)), ("Y123\n", Some(Mode::Normal)));
    }

    /// ⌫ in Replace puts back what was there, whatever typed it.
    #[test]
    fn replace_takes_what_an_input_method_and_a_paste_type() {
        let put = |m: &mut Model, text: &str, over: Option<[usize; 2]>, mark: bool| {
            m.update(Action::ViewerInput { input: caret::Input::Type { text: text.into(), over, mark }, at: 0 });
        };
        let replacing = |keys: &str| {
            let (mut m, id) = opened("12345\n", true);
            keys.split(' ').for_each(|key| pressed(&mut m, id, key));
            (m, id)
        };
        // An accent picked for a letter, at once or composed over it: that letter alone.
        for composed in [false, true] {
            let (mut m, id) = replacing("R e");
            put(&mut m, "é", Some([0, 1]), composed);
            if composed {
                put(&mut m, "é", None, false);
            }
            assert_eq!((text(&m, id).as_str(), m.viewer_mode(id)), ("é2345\n", Some(Mode::Replace)));
            keys(&mut m, &["backspace"]);
            assert_eq!((text(&m, id).as_str(), at(&m, id).1), ("12345\n", 0));
        }
        // Composed: once committed, or kept as it is.
        for kept in [false, true] {
            let (mut m, id) = replacing("R");
            put(&mut m, "ni", None, true);
            put(&mut m, "你", None, true);
            match kept {
                true => drop(m.update(Action::ViewerInput { input: caret::Input::Unmark, at: 0 })),
                false => put(&mut m, "你", None, false),
            }
            assert_eq!((text(&m, id).as_str(), at(&m, id).1), ("你2345\n", 3));
            keys(&mut m, &["backspace"]);
            assert_eq!(text(&m, id), "12345\n");
        }
        // Pasted: a line break takes none.
        let (mut m, id) = replacing("R");
        m.update(Action::ViewerInput { input: caret::Input::Paste { text: "a\nb".into() }, at: 0 });
        assert_eq!(text(&m, id), "a\nb345\n");
        keys(&mut m, &["backspace"]);
        assert_eq!(text(&m, id), "a\n2345\n");
        // The caret moved away and back: ⌫ only moves it.
        let (m, id) = replacing("R a b left right backspace");
        assert_eq!((text(&m, id).as_str(), at(&m, id).1), ("ab345\n", 1));
    }

    /// A comment written on Visual's lines, the caret still on them, is no jump.
    #[test]
    fn a_comment_written_is_no_jump() {
        let (mut m, id) = opened("one\ntwo\nthree\nfour\n", true);
        keys(&mut m, &["3", "G", "V", "j", "g", "m"]);
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("why".into()) });
        m.update(Action::InlineSubmit);
        assert_eq!((m.focused_thread(id).is_some(), at(&m, id)), (true, (14, 14)));
        keys(&mut m, &["'", "'"]);
        assert_eq!(at(&m, id), (0, 0));
    }

    /// The disk's text taken over one's own: a mark on a line both have stays on it.
    #[test]
    fn a_mark_outlives_the_disks_text_taken() {
        let (mut m, id) = opened("one\ntwo\nthree\nfour\n", true);
        keys(&mut m, &["3", "G", "m", "a", "g", "g", "x"]);
        let (text, stamp) = ("new\none\ntwo\nthree\nfour\n".into(), Some([9, 9, 9]));
        let read = Action::ViewerText { pane: id, path: PATH.into(), file: PATH.into(), text, stamp };
        m.update(read.sent_by(Origin::System));
        m.update(Action::ViewerConflict { pane: id, choice: caret::Choice::Theirs });
        keys(&mut m, &["'", "a"]);
        assert_eq!((self::text(&m, id).as_str(), line(&m, id)), ("new\none\ntwo\nthree\nfour\n", 3));
    }

    /// A line over several rows is one to `M`, and `zt` and `zb` show it whole.
    #[test]
    fn a_wrapped_line_is_one_line_on_show() {
        let (mut m, id) = opened(&"abcdefgh\n".repeat(40), true);
        let view = m.viewers.get_mut(&id).unwrap();
        view.wraps = crate::wraps::Wraps::new(vec![crate::wraps::Wrap { line: 20, starts: vec![2, 4, 6], indent: 0 }]);
        view.insets = crate::insets::Insets::default().wrapping(view.wraps.rows());
        m.update(Action::ViewerScrolled { pane: id, top: 0, most: 31, page: 12 }.sent_by(Origin::System));
        keys(&mut m, &["2", "1", "G", "5", "l"]);
        assert_eq!(keys(&mut m, &["z", "t"]), vec![Effect::ViewerScroll { pane: id, top: 19 }]);
        assert_eq!(keys(&mut m, &["z", "b"]), vec![Effect::ViewerScroll { pane: id, top: 13 }]);
        // Taller than the view, the caret's row: 22.
        m.update(Action::ViewerScrolled { pane: id, top: 13, most: 40, page: 3 }.sent_by(Origin::System));
        assert_eq!(keys(&mut m, &["z", "t"]), vec![Effect::ViewerScroll { pane: id, top: 21 }]);
        m.update(Action::ViewerScrolled { pane: id, top: 16, most: 31, page: 12 }.sent_by(Origin::System));
        keys(&mut m, &["M"]);
        assert_eq!(line(&m, id), 20);
        // `$`'s end of line is not kept by a counted `zt`.
        keys(&mut m, &["2", "l", "j", "$", "2", "z", "t"]);
        assert_eq!((line(&m, id), m.viewer(id).and_then(|v| v.caret.as_ref()).and_then(|c| c.goal)), (1, None));
    }
}
