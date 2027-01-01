//! A comment as a thread: who sees it, your replies, folded or closed, and the one in focus
//! (`]n`, a click), whose keys are `r`, `x`, ⇥ and Esc. Sent, it stays until the user closes it.
//! Its rows, quote and sending: `diff_comments`. Design: `docs/ai/editor/comments-mockup.html`.

use serde::{Deserialize, Serialize};

use super::diff_comments::{DiffComment, MAX_COMMENT, overlaps};
use super::editor::Target;
use super::{Action, Effect, Model, PaneId};
use crate::caret::Caret;
use crate::edit::Field;
use crate::inline_input::InlineInput;
use crate::viewer::Viewer;
use crate::vim_edit::{self, Mode};

/// Said when `gp` has more than one comment holds (`MAX_COMMENT`).
pub(super) const TOO_LONG: &str = "Too long for one comment (4,000 characters at most): not written up";

/// Who sees a thread. Fixed once shared (`DiffComment::shared`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    /// The workspace's agent, once sent (⌘↵).
    #[default]
    Agent,
    /// The user alone: never sent.
    Me,
    /// A pull request's: read from GitHub (`pr_comments`), or written for it (`pr_post`).
    Pr,
}

/// What the user does to a thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadAct {
    /// A click on it: its keys and its reply's row.
    Focus,
    Reply,
    /// Folded to a chip on its line, or open again.
    Fold,
    /// Gone, with an Undo.
    Close,
    /// A pull request's settled on GitHub, or reopened there: others see it at once.
    Resolve,
    /// Who sees it, or the comment being typed in it.
    To(Audience),
    /// The same: the pull request of this number, one of those its lines are in (`Model::seen_by`).
    Pr(u32),
    /// The comment being typed in the editor, bigger, or back in its field.
    Tall,
    /// The agent's answer, or the user's note, as a new comment for the pull request, to edit.
    WriteUp,
}

impl ThreadAct {
    /// Shown to `to`: a pull request by its number.
    pub fn shows(to: Audience, pr: Option<u32>) -> Self {
        pr.filter(|_| to == Audience::Pr).map_or(Self::To(to), Self::Pr)
    }

    /// Who it shows a comment to; none: another act.
    pub fn shown(self) -> Option<(Audience, Option<u32>)> {
        match self {
            Self::To(to) => Some((to, None)),
            Self::Pr(number) => Some((Audience::Pr, Some(number))),
            _ => None,
        }
    }
}

/// The comment being typed in a viewer, as its inset draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Typed {
    /// Its thread's id; a new one's, the id it will have.
    pub id: u32,
    pub rows: [u32; 2],
    pub to: Audience,
    /// The pull request it is for, or would be.
    pub pr: Option<u32>,
    /// Who sees it can no longer change.
    pub shared: bool,
    /// A new comment or an answer, not the thread's last words written again.
    pub adds: bool,
    /// In the bigger field.
    pub tall: bool,
}

impl Model {
    /// Who sees thread `id` of viewer `pane` after ⇥, `to` before it, pull request `pr` where that is one's.
    pub fn seen_next(&self, pane: PaneId, id: u32, to: Audience, pr: Option<u32>) -> ThreadAct {
        let all = self.seen_by(pane, id);
        let now = ThreadAct::shows(to, pr);
        let at = all.iter().position(|on| *on == now).map_or(0, |at| at + 1);
        all[at % all.len()]
    }

    /// What is typed in viewer `pane`: its field is in the inset of thread `id`.
    pub fn typed_comment(&self, pane: PaneId) -> Option<Typed> {
        let Some(InlineInput::Comment { pane: on, comment, reply, to, pr, tall, .. }) = &self.inline_input else {
            return None;
        };
        let rows = self.viewers.get(&pane).filter(|_| *on == pane)?.selected()?;
        let thread = comment.and_then(|id| self.diff_comments.iter().find(|c| c.id == id));
        let id = comment.unwrap_or(self.next_comment + 1);
        let spots = self.spots_of(pane, id);
        let was = thread.and_then(|c| c.spot.as_ref()).filter(|was| spots.contains(was));
        let spot = was.or(spots.first());
        Some(Typed {
            id,
            rows: thread.map_or(rows, |c| c.rows),
            to: *to,
            pr: pr.or(spot.map(|spot| spot.of.number)),
            shared: thread.is_some_and(DiffComment::shared),
            adds: *reply || comment.is_none(),
            tall: *tall,
        })
    }

    /// The comment written again or answered in the field.
    pub(super) fn typed_on(&self) -> Option<u32> {
        match &self.inline_input {
            Some(InlineInput::Comment { comment, .. }) => *comment,
            _ => None,
        }
    }

    /// The thread in focus in viewer `pane`.
    pub fn focused_thread(&self, pane: PaneId) -> Option<&DiffComment> {
        let (id, _) = self.viewers.get(&pane)?.thread?;
        self.diff_comments.iter().find(|c| c.id == id)
    }

    /// A thread's keys work in viewer `pane`: not where the editor types.
    pub fn thread_keys_shown(&self, pane: PaneId) -> bool {
        self.viewers.get(&pane).is_some_and(|view| match &view.caret {
            None => true,
            Some(_) => view.vim.as_ref().is_some_and(|vim| vim.mode == Mode::Normal),
        })
    }

    /// Its keys are the thread's in focus: not while the editor types, or vim waits for more.
    fn thread_keys(&self, pane: PaneId) -> Option<&DiffComment> {
        let view = self.viewers.get(&pane)?;
        let vim = |vim: &vim_edit::Vim| vim.mode == Mode::Normal && vim.pending().is_none() && vim.search().is_none();
        let idle = view.bracket.is_none() && !view.delete && !view.fold && view.pending == Default::default();
        let free = match (&view.caret, &view.vim) {
            (None, _) => idle,
            (Some(_), keys) => keys.as_ref().is_some_and(vim) && (idle || !view.diff),
        };
        self.focused_thread(pane).filter(|_| free)
    }

    /// `r`, `x`, ⇥ and Esc, `R` where it resolves and `gp` where it writes up, are viewer `pane`'s thread's in focus.
    pub fn thread_takes(&self, pane: PaneId, key: &str) -> bool {
        let on = self.thread_keys(pane);
        matches!(key, "r" | "x" | "tab" | "escape") && on.is_some()
            || self.writes_up(pane, key)
            || key == "R" && on.is_some_and(|c| self.resolves(c) || self.resolving(c))
    }

    /// `key` writes, answers, closes or shows to another a comment of the focused viewer: the user's
    /// alone, as each goes to the agent under their name.
    pub(super) fn thread_keyed(&self, key: &str) -> bool {
        self.keyboard_viewer().is_some_and(|id| {
            let on = |view: &Viewer| {
                let picked = view.select.is_some() || view.change_rows().is_some();
                view.delete || (picked && (view.bracket.is_none() || !view.diff))
            };
            let comments = key == "c" && self.viewers.get(&id).is_some_and(|view| !view.vim_waits() && on(view));
            // `gm`, `3gm`
            let after_g = |view: &Viewer| view.diff && view.pending.pending().is_some_and(|typed| typed.ends_with('g'));
            let comments = comments || key == "m" && self.viewers.get(&id).is_some_and(after_g);
            comments || (key != "escape" && self.thread_takes(id, key))
        })
    }

    /// `gp` in viewer `pane`: its thread in focus has words to write up for the pull request.
    fn writes_up(&self, pane: PaneId, key: &str) -> bool {
        key == "p"
            && self.viewers.get(&pane).is_some_and(|view| view.pending.after_g())
            && self.focused_thread(pane).is_some_and(|c| self.written_up(pane, c).is_some())
    }

    /// What `c` says for its pull request: the agent's last answer, or the user's whole note. None:
    /// neither, or its lines are not the pull request's in viewer `pane`.
    pub fn written_up(&self, pane: PaneId, c: &DiffComment) -> Option<String> {
        if c.outdated || c.github.is_some() || !c.spot.as_ref().is_some_and(|spot| self.posts_on(pane, spot)) {
            return None;
        }
        match c.to {
            Audience::Agent => c.said.get(*c.agents.last()?).cloned(),
            Audience::Me => Some(c.said.join("\n\n")),
            Audience::Pr => None,
        }
    }

    pub(super) fn thread_key(&mut self, pane: PaneId, key: &str, effects: &mut Vec<Effect>) -> bool {
        if !self.thread_takes(pane, key) {
            return false;
        }
        let Some(c) = self.focused_thread(pane) else { return false };
        let (id, to, pr) = (c.id, c.to, c.spot.as_ref().map(|spot| spot.of.number));
        match key {
            "r" => self.thread_act(pane, id, ThreadAct::Reply, effects),
            "x" => self.thread_act(pane, id, ThreadAct::Close, effects),
            "R" => self.thread_act(pane, id, ThreadAct::Resolve, effects),
            "p" => self.thread_act(pane, id, ThreadAct::WriteUp, effects),
            "tab" => self.thread_act(pane, id, self.seen_next(pane, id, to, pr), effects),
            _ => {
                if let Some(view) = self.viewers.get_mut(&pane) {
                    (view.thread, view.select) = (None, None);
                }
                if self.tour_stop(id).is_some()
                    && let Some((list, _)) = self.diff_tour(pane)
                {
                    self.tour_end(list);
                }
            }
        }
        true
    }

    /// `Action::Thread`: the user's act on thread `id` of viewer `pane`.
    pub(super) fn thread_act(&mut self, pane: PaneId, id: u32, act: ThreadAct, effects: &mut Vec<Effect>) {
        let may = match act {
            ThreadAct::To(to) => self.audiences(pane, id).contains(&to),
            ThreadAct::Pr(_) => self.seen_by(pane, id).contains(&act),
            _ => true,
        };
        if !may {
            return;
        }
        let to = act.shown();
        let typed = self.typed_comment(pane);
        // The comment being typed: who sees it, kept with it.
        if let (Some((audience, number)), Some(typed)) = (to, typed) {
            if let Some(InlineInput::Comment { to, pr, .. }) =
                self.inline_input.as_mut().filter(|_| typed.id == id && !typed.shared)
            {
                (*to, *pr) = (audience, number.or(*pr));
            }
            return;
        }
        if act == ThreadAct::Tall {
            if self.edits_comment() {
                self.editor_done(effects);
            } else if let Some(InlineInput::Comment { tall, .. }) =
                self.inline_input.as_mut().filter(|_| typed.is_some_and(|typed| typed.id == id))
            {
                *tall = !*tall;
                // The editor open on a message: the field alone, bigger.
                if *tall && self.editing.is_none() {
                    self.editor_start(Target::Comment, effects);
                }
            }
            return;
        }
        if !self.drawn_comments(pane).iter().any(|c| c.id == id) {
            return;
        }
        // A click on one takes the keyboard there, as one on a line does.
        if self.keyboard_viewer() != Some(pane) && pane != super::rail_review::RAIL {
            self.act(Action::Focus { pane }, effects);
        }
        let Some(at) = self.diff_comments.iter().position(|c| c.id == id) else { return };
        let c = &self.diff_comments[at];
        let act = match act {
            ThreadAct::Reply if !self.writes(c) => return,
            // On its way to GitHub.
            ThreadAct::To(_) | ThreadAct::Pr(_) | ThreadAct::Close if self.being_posted(c) => return,
            // Another's to delete or show: `x` takes back the user's answer, else folds it.
            ThreadAct::To(_) | ThreadAct::Pr(_) if c.github.is_some() => return,
            ThreadAct::Close if let Some(reply) = self.reply_on(c).cloned() => {
                self.reply_keep(id, "");
                return self.comments_stash(reply.space.clone(), Vec::new(), vec![reply]);
            }
            ThreadAct::Close if c.github.is_some() => {
                self.diff_comments[at].folded = true;
                return;
            }
            act => act,
        };
        match act {
            ThreadAct::Focus => self.thread_focus(pane, id),
            ThreadAct::Reply => {
                if !self.comment_may_start(pane) {
                    return;
                }
                self.thread_focus(pane, id);
                let c = &self.diff_comments[at];
                let (to, rows) = (c.to, c.rows);
                // One comment, or one answer, for a pull request: written again.
                let again = c.said.last().filter(|_| c.for_pr() || c.answered()).cloned();
                let text =
                    again.as_ref().map_or_else(|| Field::lines(MAX_COMMENT), |on| Field::lines_of(on, MAX_COMMENT));
                if let Some(view) = self.viewers.get_mut(&pane) {
                    view.select = Some(rows);
                }
                let reply = again.is_none();
                self.comment_quote = None;
                self.inline_input =
                    Some(InlineInput::Comment { pane, comment: Some(id), reply, to, pr: None, tall: false, text });
            }
            ThreadAct::WriteUp => {
                let (rows, words) = (c.rows, self.written_up(pane, c));
                let Some(words) = words else { return };
                // Never cut unsaid.
                if words.chars().count() > MAX_COMMENT {
                    return effects.push(Effect::Notice { text: TOO_LONG.into() });
                }
                if !self.comment_may_start(pane) {
                    return;
                }
                self.thread_focus(pane, id);
                let text = Field::lines_of(&words, MAX_COMMENT);
                let (comment, to, pr) = (None, Audience::Pr, None);
                self.comment_quote = None;
                self.inline_input =
                    Some(InlineInput::Comment { pane, comment, reply: false, to, pr, tall: false, text });
                if let Some(view) = self.viewers.get_mut(&pane) {
                    (view.select, view.reveal) = (Some(rows), Some(self.next_comment + 1));
                }
                effects.push(Effect::CommentQuote { pane, rows });
            }
            ThreadAct::Tall => {}
            ThreadAct::Resolve => self.thread_resolve(at, effects),
            ThreadAct::Fold => self.diff_comments[at].folded ^= true,
            ThreadAct::Close => {
                let gone = self.diff_comments.remove(at);
                self.comments_stash(gone.space.clone(), vec![gone], Vec::new());
            }
            ThreadAct::To(_) | ThreadAct::Pr(_) => {
                let c = &mut self.diff_comments[at];
                if let Some((to, pr)) = to.filter(|_| !c.shared()) {
                    c.to = to;
                    c.aim(pr);
                }
            }
        }
    }

    /// Thread `id`, just written in: in focus, so `r` answers it at once; the caret stays if it is on
    /// its lines.
    pub(super) fn thread_kept(&mut self, pane: PaneId, id: u32) {
        let was = self.viewers.get(&pane).and_then(|view| view.caret.as_ref()).map(|caret| caret.head);
        let on = self.viewer_on(pane).filter(|_| was.is_some());
        let places = self.viewers.get(&pane).and_then(|view| view.vim.as_ref()).map(|vim| vim.places.clone());
        self.thread_focus(pane, id);
        let rows = self.focused_thread(pane).map(|c| c.rows);
        if let (Some(head), Some(row), Some([a, b])) = (was, on, rows)
            && (a..=b).contains(&row)
            && let Some(view) = self.viewers.get_mut(&pane)
        {
            (view.caret, view.thread) = (Some(Caret::at(head)), Some((id, head)));
            // It went nowhere: no jump.
            if let (Some(vim), Some(mut places)) = (view.vim.as_mut(), places) {
                places.typed = vim.places.typed;
                vim.places = places;
            }
        }
    }

    /// Thread `id` in focus: open, the caret (or the selection) on its lines, its words on show.
    pub(super) fn thread_focus(&mut self, pane: PaneId, id: u32) {
        let Some(c) = self.diff_comments.iter_mut().find(|c| c.id == id) else { return };
        c.folded = false;
        let rows = c.rows;
        let head = self.viewer_buffer(pane).map(|b| vim_edit::first_non_blank(b, rows[0] as usize));
        self.vim_goes(pane, head);
        let Some(view) = self.viewers.get_mut(&pane) else { return };
        // What was typed of another command is not its first key.
        view.drop_typed();
        match (&mut view.caret, head) {
            (Some(caret), Some(head)) => {
                *caret = Caret::at(head);
                // A diff's lines stay lit with it.
                view.select = view.diff.then_some(rows);
            }
            _ => view.select = Some(rows),
        }
        view.thread = Some((id, head.unwrap_or(0)));
        view.reveal = Some(id);
    }

    /// `za` (`None`): the thread in focus, else the first on the caret's (or the selection's) line,
    /// folded, or open again and in focus; none there, a diff's unchanged lines. `zM`, `zR`: every
    /// thread of the view and all of those.
    pub(super) fn threads_fold(&mut self, pane: PaneId, all: Option<bool>) {
        let Some(view) = self.viewers.get(&pane) else { return };
        let at = self.viewer_on(pane).unwrap_or(view.here());
        let here = |c: &&&DiffComment| overlaps(c.rows, [at, at]);
        let comments = self.drawn_comments(pane);
        let one = self.focused_thread(pane).or_else(|| comments.iter().find(here).copied());
        let ids: Vec<u32> = match all {
            Some(_) => comments.iter().map(|c| c.id).collect(),
            None => one.map(|c| c.id).into_iter().collect(),
        };
        match all {
            Some(fold) => self.diff_folds(pane, fold),
            None if ids.is_empty() => return self.diff_fold_near(pane, at),
            None => {}
        }
        for c in self.diff_comments.iter_mut().filter(|c| ids.contains(&c.id)) {
            c.folded = all.unwrap_or(!c.folded);
        }
        // Opened by `za`, it is in focus again: `r` and `x` are its own.
        if let (None, &[id]) = (all, &ids[..])
            && self.diff_comments.iter().any(|c| c.id == id && !c.folded)
        {
            self.thread_focus(pane, id);
        }
    }

    /// After every step: a thread loses the focus once closed, folded, or the caret or the
    /// selection is elsewhere. Closed, its lines are picked no more: the foot has its Undo.
    pub(super) fn settle_threads(&mut self) {
        let on = |view: &Viewer, (id, at): (u32, usize)| {
            let Some(c) = self.diff_comments.iter().find(|c| c.id == id && !c.folded) else {
                return false;
            };
            match &view.caret {
                Some(caret) => caret.head == at && caret.anchor == at,
                None => view.select == Some(c.rows),
            }
        };
        let gone: Vec<PaneId> = (self.viewers.iter())
            .filter(|(_, view)| view.thread.is_some_and(|thread| !on(view, thread)))
            .map(|(pane, _)| *pane)
            .collect();
        for pane in gone {
            if let Some(view) = self.viewers.get_mut(&pane) {
                let closed = view.thread.is_some_and(|(id, _)| self.diff_comments.iter().all(|c| c.id != id));
                if view.diff && view.caret.is_some() || closed && view.caret.is_none() {
                    view.select = None;
                }
                view.thread = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Edit;
    use crate::model::{Action, Origin};
    use crate::viewer::Read;

    /// A diff of 40 rows, a comment on each of `rows`.
    fn diff(rows: &[[u32; 2]]) -> (Model, PaneId) {
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let pane = m.focused.unwrap_or_default();
        let read = Read::Diff {
            rows: 40,
            hunks: vec![0],
            ends: vec![],
            added: 3,
            removed: 1,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![],
        };
        m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane, top: 0, most: 30, page: 10 }.sent_by(Origin::System));
        for rows in rows {
            m.viewers.get_mut(&pane).map(|view| view.select = Some(*rows));
            keys(&mut m, "c");
            write(&mut m, "first");
            keys(&mut m, "escape");
        }
        (m, pane)
    }

    fn keys(m: &mut Model, keys: &str) {
        for key in keys.split(' ') {
            m.update(Action::ViewerKey { key: key.into() });
        }
    }

    fn write(m: &mut Model, words: &str) {
        m.update(Action::FieldEdit { edit: Edit::Insert(words.into()) });
        m.update(Action::InlineSubmit);
    }

    fn act(m: &mut Model, pane: PaneId, thread: u32, act: ThreadAct) {
        m.update(Action::Thread { pane, thread, act });
    }

    #[test]
    fn a_step_focuses_a_thread_and_r_answers_it() {
        let (mut m, pane) = diff(&[[2, 4]]);
        assert!(!m.thread_takes(pane, "r"), "none in focus");
        keys(&mut m, "] n");
        assert_eq!(m.focused_thread(pane).map(|c| c.id), Some(1));
        keys(&mut m, "r");
        let typed = m.typed_comment(pane).unwrap();
        assert_eq!((typed.id, typed.rows, typed.adds, typed.shared), (1, [2, 4], true, false));
        write(&mut m, " more ");
        assert_eq!(m.diff_comments[0].said, ["first", "more"]);
        assert_eq!((m.inline_input.is_none(), m.diff_comments[0].rows), (true, [2, 4]));
        // Kept, it is in focus: `r` answers it again. A move leaves it, extending nothing.
        assert!(m.thread_takes(pane, "r"));
        keys(&mut m, "3 j");
        assert_eq!((m.focused_thread(pane).is_none(), m.viewers[&pane].select), (true, None));
        // `c` on it: its last words again; with none, those alone go.
        keys(&mut m, "[ n c");
        assert_eq!(m.field().map(|(_, field)| field.text().to_string()).as_deref(), Some("more"));
        m.update(Action::FieldEdit { edit: Edit::SelectAll });
        m.update(Action::FieldEdit { edit: Edit::Cut });
        m.update(Action::InlineSubmit);
        assert_eq!(m.diff_comments[0].said, ["first"]);
        // A move, or Esc, leaves it.
        keys(&mut m, "] n j");
        assert!(m.focused_thread(pane).is_none());
        keys(&mut m, "escape ] n escape");
        assert!(m.focused_thread(pane).is_none() && m.viewers[&pane].select.is_none());
    }

    #[test]
    fn sent_a_thread_stays_its_audience_fixed_and_only_what_is_new_waits() {
        let (mut m, pane) = diff(&[[2, 2], [6, 6]]);
        act(&mut m, pane, 2, ThreadAct::To(Audience::Me));
        assert_eq!(m.space_comments().iter().map(|c| c.id).collect::<Vec<_>>(), [1], "mine is never sent");
        // No agent: the new-task box holds it. Esc sends nothing; its task filed, it is sent.
        m.update(Action::DiffCommentsSend);
        m.update(Action::CloseCompose);
        assert_eq!((m.space_comments().len(), m.diff_comments[0].sent), (1, 0));
        m.update(Action::DiffCommentsSend);
        m.update(Action::ComposeSubmit { open: false });
        assert!(m.compose.is_none() && m.space_comments().is_empty() && !m.comments_send_takes());
        assert_eq!(m.diff_comments.len(), 2);
        act(&mut m, pane, 1, ThreadAct::To(Audience::Me));
        assert_eq!(m.diff_comments.iter().find(|c| c.id == 1).map(|c| c.to), Some(Audience::Agent), "shared: fixed");
        // `gm` or `c` on one sent answers it: what was sent is never written again.
        m.viewers.get_mut(&pane).unwrap().select = Some([2, 2]);
        keys(&mut m, "c");
        write(&mut m, "and this");
        let said = super::super::diff_comments::message(&m.space_comments(), false);
        assert!(said.contains("sent before") && said.ends_with("\nand this") && !said.contains("first"), "{said}");
        // The tray's × takes back the answer alone; Undo gives it again.
        m.update(Action::DiffCommentsDiscard);
        let said = |m: &Model| m.diff_comments.iter().find(|c| c.id == 1).map(|c| c.said.len());
        assert_eq!((said(&m), m.diff_comments.len()), (Some(1), 2));
        // Closed after it, one Undo: the thread as it was before both.
        act(&mut m, pane, 1, ThreadAct::Close);
        assert_eq!(said(&m), None);
        m.update(Action::DiffCommentsUndo);
        assert_eq!((said(&m), m.diff_comments.len()), (Some(2), 2));
    }

    #[test]
    fn tab_says_who_sees_it_while_typed_or_in_focus() {
        let (mut m, pane) = diff(&[[2, 2]]);
        keys(&mut m, "] n tab");
        assert_eq!(m.diff_comments[0].to, Audience::Me);
        keys(&mut m, "r");
        act(&mut m, pane, 1, ThreadAct::To(Audience::Agent));
        assert_eq!(m.typed_comment(pane).map(|typed| typed.to), Some(Audience::Agent));
        assert_eq!(m.diff_comments[0].to, Audience::Me, "kept with ↵ alone");
        write(&mut m, "x");
        assert_eq!(m.diff_comments[0].to, Audience::Agent);
    }

    #[test]
    fn za_folds_the_one_here_z_m_every_one_and_a_step_opens_it() {
        let (mut m, pane) = diff(&[[0, 2], [6, 6]]);
        let folded = |m: &Model| m.viewer_comments(pane).iter().map(|c| c.folded).collect::<Vec<_>>();
        keys(&mut m, "z a");
        assert_eq!(folded(&m), [true, false], "at the view's top line");
        keys(&mut m, "z M");
        assert_eq!(folded(&m), [true, true]);
        keys(&mut m, "] n");
        assert_eq!((folded(&m), m.focused_thread(pane).map(|c| c.id)), (vec![false, true], Some(1)));
        keys(&mut m, "z a");
        assert!(m.focused_thread(pane).is_none(), "folded, not in focus");
        keys(&mut m, "z a");
        assert!(m.focused_thread(pane).is_some(), "open again, in focus");
        keys(&mut m, "z a");
        keys(&mut m, "z R");
        assert_eq!(folded(&m), [false, false]);
        // `z` then another key: that key's own.
        keys(&mut m, "z j");
        assert_eq!((folded(&m), m.viewer_pending()), (vec![false, false], None));
    }

    #[test]
    fn x_closes_with_an_undo_and_only_the_user_acts() {
        let (mut m, pane) = diff(&[[2, 2]]);
        for act in [ThreadAct::Close, ThreadAct::Reply] {
            let act = Action::Thread { pane, thread: 1, act };
            assert_eq!(m.refusal(&act, Origin::Socket), Some(super::super::diff_comments::USERS_ALONE));
        }
        // Nor by its keys: a client's `]n` may go there, no further.
        keys(&mut m, "] n");
        for key in ["r", "x", "tab"] {
            let key = Action::ViewerKey { key: key.into() };
            assert_eq!(m.refusal(&key, Origin::Socket), Some(super::super::diff_comments::USERS_ALONE));
        }
        // `c` writes one, `dc` closes it; `]c` only moves.
        let c = Action::ViewerKey { key: "c".into() };
        assert_eq!(m.refusal(&c, Origin::Socket), Some(super::super::diff_comments::USERS_ALONE));
        keys(&mut m, "d");
        assert_eq!(m.refusal(&c, Origin::Socket), Some(super::super::diff_comments::USERS_ALONE));
        keys(&mut m, "escape ]");
        assert_eq!(m.refusal(&c, Origin::Socket), None);
        keys(&mut m, "escape ] n ]");
        assert!(!m.thread_keyed("c"));
        m.viewers.get_mut(&pane).unwrap().diff = false;
        assert!(m.thread_keyed("c"), "a file has no `]c`: it writes one");
        m.viewers.get_mut(&pane).unwrap().diff = true;
        // Nor into the field the user has open.
        keys(&mut m, "escape ] n r");
        for typed in
            [Action::FieldEdit { edit: Edit::Insert("theirs".into()) }, Action::InlineSubmit, Action::InlineCancel]
        {
            assert_eq!(m.refusal(&typed, Origin::Socket), Some(super::super::diff_comments::USERS_ALONE));
        }
        m.update(Action::InlineCancel);
        keys(&mut m, "escape ] n x");
        assert!(m.diff_comments.is_empty() && m.space_discarded().is_some_and(|gone| gone.count == 1));
        m.update(Action::DiffCommentsUndo);
        assert_eq!(m.viewer_comments(pane).len(), 1);
    }

    #[test]
    fn undo_keeps_what_was_answered_since() {
        let (mut m, pane) = diff(&[[2, 2]]);
        m.diff_comments[0].sent = 1;
        let answer = |m: &mut Model, words: &str| {
            act(m, pane, 1, ThreadAct::Reply);
            write(m, words);
        };
        answer(&mut m, "cut");
        m.update(Action::DiffCommentsDiscard);
        answer(&mut m, "since");
        m.diff_comments[0].sent = 2;
        m.update(Action::DiffCommentsUndo);
        let c = &m.diff_comments[0];
        assert_eq!((c.said.join(" "), c.sent), ("first since cut".into(), 2));
        // Closed after it: all of it back.
        m.update(Action::DiffCommentsDiscard);
        answer(&mut m, "then");
        act(&mut m, pane, 1, ThreadAct::Close);
        m.update(Action::DiffCommentsUndo);
        assert_eq!(m.diff_comments[0].said, ["first", "since", "then", "cut"]);
    }

    #[test]
    fn boxed_a_comment_is_sent_only_with_its_words_by_the_user_also_from_a_draft_put_aside() {
        let boxed = || {
            let (mut m, _) = diff(&[[2, 2]]);
            m.update(Action::DiffCommentsSend);
            m
        };
        let sent = |m: &Model| m.diff_comments[0].sent;
        let mut m = boxed();
        m.update(Action::FieldEdit { edit: Edit::Insert("theirs".into()) }.sent_by(Origin::Socket));
        let submit = Action::ComposeSubmit { open: false };
        assert_eq!(m.refusal(&submit, Origin::Socket), Some(super::super::diff_comments::USERS_ALONE));
        // Its words replaced: a task without them.
        m.update(Action::FieldEdit { edit: Edit::SelectAll });
        m.update(Action::FieldEdit { edit: Edit::Insert("fix the build".into()) });
        m.update(submit.clone());
        assert_eq!((m.compose.is_none(), sent(&m)), (true, 0));
        // Put aside, then taken back.
        let mut m = boxed();
        m.put_compose_aside();
        assert_eq!((m.compose.is_none(), sent(&m)), (true, 0));
        m.update(Action::OpenCompose { text: String::new() });
        m.update(submit);
        assert_eq!((m.compose.is_none(), sent(&m)), (true, 1));
        // The task it filed is whose agent answers.
        let task = m.tasks.all().map(|task| task.id).max().unwrap();
        assert_eq!(m.comment_unanswerable(task, 1, "done"), None);
        // More words in a box put aside, answered meanwhile: sent once it is back, to the new task.
        m.diff_comments[0].said.push("and this".into());
        m.update(Action::DiffCommentsSend);
        m.put_compose_aside();
        m.update(Action::CommentReply { task, comment: 1, text: "done".into() }.sent_by(Origin::Socket));
        m.update(Action::OpenCompose { text: String::new() });
        m.update(Action::ComposeSubmit { open: false });
        let next = m.tasks.all().map(|task| task.id).max().unwrap();
        assert!(next > task && !m.diff_comments[0].waits());
        assert_eq!(m.comment_unanswerable(next, 1, "done"), None);
        // Its number taken from the line: sent, with no one to answer.
        let mut m = boxed();
        let line = m.compose.as_ref().unwrap().text().replace("[comment 1]", "");
        m.update(Action::FieldEdit { edit: Edit::SelectAll });
        m.update(Action::FieldEdit { edit: Edit::Insert(line) });
        m.update(Action::ComposeSubmit { open: false });
        assert_eq!((sent(&m), m.diff_comments[0].asked), (1, None));
    }

    #[test]
    fn a_click_on_a_thread_takes_the_keyboard_and_drops_what_was_typed() {
        let (mut m, pane) = diff(&[[2, 2]]);
        m.update(Action::Split { axis: crate::layout::Axis::Right, kind: crate::model::Kind::Terminal });
        let other = m.focused.unwrap();
        m.update(Action::Focus { pane });
        keys(&mut m, "z");
        m.update(Action::Focus { pane: other });
        assert!(!m.viewers[&pane].fold, "nothing typed waits in a pane with no keys");
        act(&mut m, pane, 1, ThreadAct::Focus);
        assert_eq!(m.focused, Some(pane));
        // `]z`: `]` waits no more.
        keys(&mut m, "] z a");
        assert_eq!((m.diff_comments[0].folded, m.viewers[&pane].bracket), (true, None));
        keys(&mut m, "3 ]");
        act(&mut m, pane, 1, ThreadAct::Focus);
        assert!(m.thread_takes(pane, "r"));
    }

    #[test]
    fn a_field_typed_in_off_the_view_comes_back_and_shows_in_a_thread_taller_than_it() {
        let (mut m, pane) = diff(&[[20, 20]]);
        let scrolled = |top| Action::ViewerScrolled { pane, top, most: 40, page: 10 }.sent_by(Origin::System);
        let inset = |rows| {
            let insets = vec![crate::insets::Inset { id: 1, after: 20, rows }];
            Action::ViewerInsets { pane, insets }.sent_by(Origin::System)
        };
        m.update(inset(2));
        keys(&mut m, "] n r");
        m.update(inset(15));
        m.update(scrolled(18));
        let view = &m.viewers[&pane];
        // Its last row, 35, clear of the foot.
        assert_eq!(view.top, 36 - view.clear());
        for away in [0, 40] {
            m.update(scrolled(away));
            m.update(Action::FieldEdit { edit: Edit::Insert("x".into()) });
            let view = &m.viewers[&pane];
            assert!(view.top <= 35 && 35 < view.top + 10, "from {away}: {}", view.top);
        }
        // The same in the editor.
        act(&mut m, pane, 1, ThreadAct::Tall);
        for key in ["x", "h"] {
            m.update(scrolled(0));
            keys(&mut m, key);
            let view = &m.viewers[&pane];
            assert!(view.top <= 35 && 35 < view.top + 10, "by {key}: {}", view.top);
        }
    }

    #[test]
    fn closed_in_focus_or_from_the_tray_a_thread_leaves_no_lines_picked() {
        for close in [Action::DiffCommentsDiscard, Action::Thread { pane: 1, thread: 1, act: ThreadAct::Close }] {
            let (mut m, pane) = diff(&[[2, 4]]);
            keys(&mut m, "] n");
            assert_eq!((m.viewers[&pane].select, pane), (Some([2, 4]), 1));
            m.update(close);
            assert_eq!((m.viewers[&pane].select, m.space_discarded().map(|gone| gone.count)), (None, Some(1)));
        }
    }

    /// ⌃G on a comment: its words in the editor, back in its field by ⌃G or ⌘S, where ↵ keeps them.
    #[test]
    fn a_comment_is_typed_in_the_editor_and_kept_from_its_field() {
        use crate::caret::Input;
        use crate::model::editor::DRAFT;
        let (mut m, pane) = diff(&[[2, 2]]);
        let typed = |m: &mut Model, text: &str| {
            m.update(Action::ViewerInput { input: Input::Paste { text: text.into() }, at: 1 })
        };
        let field = |m: &Model| m.field().map(|(_, field)| field.text().to_string());
        keys(&mut m, "] n r");
        m.update(Action::FieldEdit { edit: Edit::Insert("one".into()) });
        for back in ["ctrl-g", "cmd-s"] {
            act(&mut m, pane, 1, ThreadAct::Tall);
            assert_eq!((m.keyboard_editor(), field(&m), m.editor_shown()), (Some(DRAFT), None, false));
            // A click in it, and who sees it: it stays open.
            act(&mut m, pane, 1, ThreadAct::To(Audience::Me));
            typed(&mut m, "\ntwo");
            assert!(m.edits_comment());
            keys(&mut m, back);
            assert!(m.editing.is_none() && m.viewer(DRAFT).is_none());
            assert_eq!(m.typed_comment(pane).map(|typed| typed.tall), Some(false));
        }
        assert_eq!(field(&m).as_deref(), Some("one\ntwo\ntwo"));
        // Never kept, nor the others sent, from the editor.
        act(&mut m, pane, 1, ThreadAct::Tall);
        assert!(!m.comments_send_takes());
        m.update(Action::InlineSubmit);
        assert_eq!((m.diff_comments[0].said.len(), m.edits_comment()), (1, false));
        m.update(Action::InlineSubmit);
        assert_eq!(m.diff_comments[0].said[1], "one\ntwo\ntwo");

        // Left while typed there: its words go to the clipboard, and that is said.
        keys(&mut m, "r");
        act(&mut m, pane, 1, ThreadAct::Tall);
        typed(&mut m, "kept");
        let effects = m.update(Action::Thread { pane, thread: 1, act: ThreadAct::Focus });
        assert!(effects.contains(&Effect::Clip { text: "kept".into() }), "{effects:?}");
        assert!(m.editing.is_none() && m.editor_note().is_some_and(|note| note.contains("clipboard")));
        assert_eq!(m.diff_comments[0].said.len(), 2);

        // Its file closed under it: the same.
        keys(&mut m, "r");
        act(&mut m, pane, 1, ThreadAct::Tall);
        typed(&mut m, "kept too");
        // No client closes it.
        let close = Action::Close { pane: Some(pane) };
        assert!(m.update(close.sent_by(Origin::Socket)).is_empty() && m.edits_comment());
        assert!(m.update(Action::CloseTab { index: None }.sent_by(Origin::Socket)).is_empty());
        assert!(m.edits_comment());
        let effects = m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::System));
        assert!(effects.contains(&Effect::Clip { text: "kept too".into() }), "{effects:?}");
        assert!(m.editing.is_none() && m.viewer(DRAFT).is_none());
    }

    #[test]
    fn a_field_grows_and_back_and_keeps_its_line_breaks() {
        let (mut m, pane) = diff(&[[2, 2]]);
        keys(&mut m, "] n r");
        let tall = |m: &Model| m.typed_comment(pane).map(|typed| typed.tall);
        assert_eq!(tall(&m), Some(false));
        act(&mut m, pane, 1, ThreadAct::Tall);
        assert_eq!(tall(&m), Some(true));
        act(&mut m, pane, 1, ThreadAct::Tall);
        assert_eq!(tall(&m), Some(false));
        write(&mut m, "one\ntwo");
        assert_eq!(m.diff_comments[0].said[1], "one\ntwo");
    }

    #[test]
    fn the_users_own_comment_counts_as_unsent_at_quit_and_one_sent_does_not() {
        let (mut m, pane) = diff(&[[2, 2]]);
        act(&mut m, pane, 1, ThreadAct::To(Audience::Me));
        assert_eq!(m.unsent().len(), 1);
        act(&mut m, pane, 1, ThreadAct::To(Audience::Agent));
        m.update(Action::DiffCommentsSend);
        m.update(Action::ComposeSubmit { open: false });
        assert!(m.unsent().is_empty(), "{:?}", m.unsent());
    }
}
