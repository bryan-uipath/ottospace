//! Comments on a diff's rows or a file's lines (`diff_comments` flag): `V` picks rows in a viewer
//! and moves extend them, `c` writes a comment on them, `]n` and `[n` go between comments, `dc`
//! deletes one. Each is its workspace's, in memory. See `docs/ai/review/diff-comments-mockup.html`.

use serde::Serialize;

use super::spaces::Owner;
use super::{Effect, Kind, Model, PaneId};
use crate::edit::Field;
use crate::features::Feature;
use crate::marks::MarkInput;
use crate::viewer::Viewer;
use crate::vim::{self, Press};

/// The longest comment, in characters.
pub const MAX_COMMENT: usize = 4000;

/// A comment on rows of one view of a file. In the state: its id and rows, never its words.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DiffComment {
    pub id: u32,
    #[serde(skip)]
    pub space: Owner,
    /// The file, as its viewer's pane names it.
    #[serde(skip)]
    pub path: String,
    /// On a diff (rows) or the file (lines); a diff's from its review base, if any (`#684`, `main`).
    pub diff: bool,
    #[serde(skip)]
    pub base: Option<String>,
    /// Its first and last row, from 0.
    pub rows: [u32; 2],
    #[serde(skip)]
    pub text: String,
}

impl DiffComment {
    /// On the rows `view` of `path` shows, in `space`.
    fn of(&self, space: &Owner, path: &str, view: &Viewer) -> bool {
        self.space == *space && self.path == path && self.diff == view.diff && self.base == base(view)
    }
}

fn base(view: &Viewer) -> Option<String> {
    view.base.as_ref().map(|base| base.base.clone())
}

fn overlaps(rows: [u32; 2], with: [u32; 2]) -> bool {
    rows[0] <= with[1] && with[0] <= rows[1]
}

impl Model {
    /// The comments viewer `pane` shows, first row first.
    pub fn viewer_comments(&self, pane: PaneId) -> Vec<&DiffComment> {
        let (Some(view), Some(Kind::File { path })) = (self.viewers.get(&pane), self.pane(pane).map(|p| &p.kind))
        else {
            return Vec::new();
        };
        let Some(space) = self.pane_space(pane) else { return Vec::new() };
        let mut on: Vec<_> = self.diff_comments.iter().filter(|c| c.of(space, path, view)).collect();
        on.sort_by_key(|c| c.rows);
        on
    }

    /// The comment viewer `pane`'s selection is on: the one on its rows exactly, else the first it
    /// overlaps. What the foot shows, `c` writes again and `dc` deletes.
    pub fn selected_comment(&self, pane: PaneId) -> Option<&DiffComment> {
        let rows = self.viewers.get(&pane)?.selected()?;
        let comments = self.viewer_comments(pane);
        let exact = comments.iter().find(|c| c.rows == rows);
        exact.or_else(|| comments.iter().find(|c| overlaps(c.rows, rows))).copied()
    }

    /// The workspace of the tab that holds `pane`.
    fn pane_space(&self, pane: PaneId) -> Option<&Owner> {
        let tab = self.tab_of(pane)?;
        self.tabs.iter().find(|open| open.id == tab).map(|open| &open.space)
    }

    /// A key of the focused viewer `id` while comments are on: `V`, a move of its selection, Esc,
    /// `c`, `d` `c`. `None`: not a comment's key.
    pub(super) fn viewer_comment_key(&mut self, id: PaneId, key: &str) -> Option<Vec<Effect>> {
        let view = self.viewers.get_mut(&id).filter(|view| view.selectable())?;
        let last = view.rows().saturating_sub(1);
        if std::mem::take(&mut view.delete) && key == "c" {
            let gone = self.selected_comment(id).map(|c| c.id);
            self.diff_comments.retain(|c| Some(c.id) != gone);
            self.viewers.get_mut(&id)?.select = None;
            return Some(Vec::new());
        }
        let mut effects = Vec::new();
        match (key, view.select) {
            ("V", Some(_)) => view.select = None,
            ("V", None) => {
                let at = view.top.min(last);
                (view.select, view.pending) = (Some([at, at]), vim::Keys::default());
            }
            ("escape", Some(_)) => (view.select, view.pending) = (None, vim::Keys::default()),
            ("d", Some(_)) => view.delete = true,
            // Vim's `o`: the other end moves next.
            ("o", Some([anchor, cursor])) => view.select = Some([cursor, anchor]),
            ("c", Some(_)) => self.comment_open(id),
            (_, Some([anchor, cursor])) => match view.pending.press(key) {
                Press::Move { motion, count } => {
                    let cursor = vim::moved(motion, count, cursor, last, view.page);
                    view.select = Some([anchor, cursor]);
                    // The cursor stays on show.
                    let page = view.page.max(1);
                    let top = if cursor < view.top {
                        cursor
                    } else if cursor >= view.top.saturating_add(page) {
                        cursor + 1 - page
                    } else {
                        view.top
                    };
                    let top = view.most.map_or(top, |most| top.min(most));
                    if top != view.top {
                        view.top = top;
                        effects.push(Effect::ViewerScroll { pane: id, top });
                    }
                }
                Press::Pending | Press::Cleared => {}
                Press::Unbound => return None,
            },
            _ => return None,
        }
        Some(effects)
    }

    /// True if `key` is a comment's in `view`, as `viewer_comment_key` takes it.
    pub(super) fn viewer_comment_takes(&self, view: &Viewer, key: &str) -> bool {
        self.features.on(Feature::DiffComments)
            && view.selectable()
            && match view.select {
                None => key == "V",
                Some(_) => matches!(key, "V" | "escape" | "c" | "d" | "o") || view.pending.takes(key),
            }
    }

    /// `c` over a selection: a field for its comment, the one it overlaps written again.
    fn comment_open(&mut self, id: PaneId) {
        let old = self.selected_comment(id);
        let (comment, words) = old.map_or((None, ""), |c| (Some(c.id), c.text.as_str()));
        let text = Field::new(words, MAX_COMMENT);
        if self.mark_input_may_start() {
            self.mark_input = Some(MarkInput::Comment { pane: id, comment, text });
        }
    }

    /// ↵ in a comment's field: kept on the selection (`comment`'s words replaced), or with no
    /// words, deleted.
    pub(crate) fn comment_keep(&mut self, pane: PaneId, comment: Option<u32>, words: &str) {
        self.mark_input = None;
        let (Some(rows), Some(path)) = (self.viewers.get(&pane).and_then(Viewer::selected), self.file_path(pane))
        else {
            return;
        };
        let Some(view) = self.viewers.get_mut(&pane) else { return };
        view.select = None;
        self.diff_comments.retain(|c| Some(c.id) != comment);
        let text = words.trim();
        if text.is_empty() {
            return;
        }
        self.next_comment += 1;
        let (diff, base) = (view.diff, base(view));
        let Some(space) = self.pane_space(pane).cloned() else { return };
        let id = comment.unwrap_or(self.next_comment);
        self.diff_comments.push(DiffComment { id, space, path, diff, base, rows, text: text.into() });
    }

    /// `]n` or `[n`: the next comment after the selection (or from the top), or the one before,
    /// selected and on show.
    pub(super) fn comment_step(&mut self, id: PaneId, forward: bool) -> Vec<Effect> {
        let Some(view) = self.viewers.get(&id) else { return Vec::new() };
        let from = view.selected().map(|[first, _]| (first, true)).unwrap_or((view.top, false));
        let rows = view.rows();
        // One past the file's end since a read: not stepped to (part 2 anchors it again).
        let comments: Vec<_> = self.viewer_comments(id).into_iter().filter(|c| c.rows[1] < rows).collect();
        let to = match forward {
            true => comments.iter().find(|c| c.rows[0] > from.0 || (!from.1 && c.rows[0] == from.0)),
            false => comments.iter().rev().find(|c| c.rows[0] < from.0),
        };
        let Some(rows) = to.map(|c| c.rows) else { return Vec::new() };
        let Some(view) = self.viewers.get_mut(&id) else { return Vec::new() };
        view.select = Some(rows);
        let page = view.page.max(1);
        if rows[0] < view.top || rows[1] >= view.top.saturating_add(page) {
            view.top = view.most.map_or(rows[0], |most| rows[0].min(most));
            return vec![Effect::ViewerScroll { pane: id, top: view.top }];
        }
        Vec::new()
    }

    fn file_path(&self, pane: PaneId) -> Option<String> {
        match &self.pane(pane)?.kind {
            Kind::File { path } => Some(path.clone()),
            _ => None,
        }
    }

    /// Comments off: no selection and no field. A gone workspace's comments go with it; a comment's
    /// field with its pane's selection.
    pub(super) fn settle_diff_comments(&mut self) {
        let on = self.features.on(Feature::DiffComments);
        for view in self.viewers.values_mut() {
            let rows = view.rows();
            if !on || !view.selectable() || view.select.is_some_and(|[a, b]| a.max(b) >= rows) {
                (view.select, view.delete) = (None, false);
            }
            // A file's `]` waits only for `n`.
            if !on && !view.diff {
                view.bracket = None;
            }
        }
        if let Some(MarkInput::Comment { pane, .. }) = &self.mark_input
            && (self.pane(*pane).is_none() || self.viewers.get(pane).is_none_or(|view| view.select.is_none()))
        {
            self.mark_input = None;
        }
        let spaces = &self.spaces;
        self.diff_comments.retain(|c| on && spaces.iter().any(|space| space.of == c.space));
    }
}

#[cfg(test)]
mod tests {
    use crate::edit::Edit;
    use crate::features::{Feature, Features};
    use crate::model::{Action, Model, Origin};
    use crate::viewer::Read;

    /// A diff of 40 rows on show, 10 a page, focused.
    fn diff() -> (Model, u32) {
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let pane = m.focused.unwrap_or_default();
        let read = Read::Diff { rows: 40, hunks: vec![0], added: 3, removed: 1, cut: false };
        m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane, top: 0, most: 30, page: 10 }.sent_by(Origin::System));
        (m, pane)
    }

    fn keys(m: &mut Model, keys: &[&str]) {
        for key in keys {
            m.update(Action::ViewerKey { key: (*key).into() });
        }
    }

    fn write(m: &mut Model, words: &str) {
        m.update(Action::FieldEdit { edit: Edit::Insert(words.into()) });
        m.update(Action::MarkSubmit);
    }

    #[test]
    fn v_picks_rows_moves_extend_them_and_c_keeps_a_comment_on_them() {
        let (mut m, pane) = diff();
        keys(&mut m, &["j", "j", "V", "3", "j"]);
        assert_eq!(m.viewers[&pane].select, Some([2, 5]));
        keys(&mut m, &["c"]);
        write(&mut m, "  rename this  ");
        let [c] = m.viewer_comments(pane)[..] else { panic!("one comment") };
        assert_eq!((c.rows, c.text.as_str()), ([2, 5], "rename this"));
        assert_eq!(m.viewers[&pane].select, None, "kept, the selection ends");
    }

    #[test]
    fn the_cursor_stays_on_show_and_esc_ends_the_selection() {
        let (mut m, pane) = diff();
        keys(&mut m, &["V", "1", "5", "j"]);
        assert_eq!((m.viewers[&pane].select, m.viewers[&pane].top), (Some([0, 15]), 6));
        keys(&mut m, &["o", "3", "j"]);
        assert_eq!(m.viewers[&pane].selected(), Some([3, 15]), "o: the start moves");
        keys(&mut m, &["3", "escape"]);
        assert_eq!(m.viewers[&pane].select, None, "with a count typed too");
    }

    #[test]
    fn bracket_n_goes_between_comments_and_dc_deletes_one() {
        let (mut m, pane) = diff();
        for (at, words) in [(3, "a"), (20, "b")] {
            m.viewers.get_mut(&pane).map(|view| view.select = Some([at, at + 1]));
            keys(&mut m, &["c"]);
            write(&mut m, words);
        }
        keys(&mut m, &["]", "n"]);
        assert_eq!(m.viewers[&pane].select, Some([3, 4]));
        keys(&mut m, &["]", "n"]);
        assert_eq!((m.viewers[&pane].select, m.viewers[&pane].top), (Some([20, 21]), 20));
        keys(&mut m, &["[", "n"]);
        assert_eq!(m.viewers[&pane].select, Some([3, 4]));
        keys(&mut m, &["d", "c"]);
        let left: Vec<_> = m.viewer_comments(pane).iter().map(|c| c.text.clone()).collect();
        assert_eq!(left, ["b"]);
    }

    #[test]
    fn dc_deletes_only_the_comment_selected_and_a_step_between_drops_the_d() {
        let (mut m, pane) = diff();
        for at in [2, 5] {
            m.viewers.get_mut(&pane).map(|view| view.select = Some([at, at]));
            keys(&mut m, &["c"]);
            write(&mut m, "x");
        }
        m.viewers.get_mut(&pane).map(|view| view.select = Some([2, 5]));
        keys(&mut m, &["d", "c"]);
        assert_eq!(m.viewer_comments(pane).iter().map(|c| c.rows).collect::<Vec<_>>(), [[5, 5]]);
        keys(&mut m, &["]", "n", "d", "[", "n", "c"]);
        assert!(m.field().is_some_and(|(of, _)| of == "comment"), "d dropped: c writes");
        assert_eq!(m.viewer_comments(pane).len(), 1);
    }

    #[test]
    fn c_on_a_comment_writes_it_again_and_no_words_delete_it() {
        let (mut m, pane) = diff();
        keys(&mut m, &["V", "c"]);
        write(&mut m, "first");
        keys(&mut m, &["]", "n", "c"]);
        assert_eq!(m.field().map(|(_, field)| field.text().to_string()), Some("first".into()));
        write(&mut m, " then");
        assert_eq!(m.viewer_comments(pane).iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["first then"]);
        keys(&mut m, &["]", "n", "c"]);
        m.update(Action::FieldEdit { edit: Edit::SelectAll });
        m.update(Action::FieldEdit { edit: Edit::Cut });
        m.update(Action::MarkSubmit);
        assert!(m.viewer_comments(pane).is_empty());
    }

    #[test]
    fn a_comment_goes_with_its_workspace_when_a_task_starts_in_it() {
        let mut m = Model::default();
        m.update(Action::WorkbookNew { uid: "9f3a61c2d4e5b708".into() });
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let pane = m.focused.unwrap_or_default();
        let read = Read::Diff { rows: 40, hunks: vec![0], added: 3, removed: 1, cut: false };
        m.update(Action::ViewerRead { pane, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        keys(&mut m, &["V", "c"]);
        write(&mut m, "kept");
        assert_eq!(m.viewer_comments(pane).len(), 1);
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.update(Action::ComposeEnter);
        assert!(m.space().task().is_some(), "the workspace is the task's: {:?}", m.space());
        assert_eq!(m.viewer_comments(pane).iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["kept"]);
    }

    #[test]
    fn off_no_key_is_a_comments_and_none_are_kept() {
        let (mut m, pane) = diff();
        keys(&mut m, &["V", "c"]);
        write(&mut m, "kept");
        m.update(Action::SetFeatures { features: Features::all().with(Feature::DiffComments, false) });
        assert!(m.diff_comments.is_empty());
        keys(&mut m, &["V"]);
        assert_eq!(m.viewers[&pane].select, None);
    }
}
