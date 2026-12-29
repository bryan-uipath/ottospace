//! A file's breadcrumbs, in its pane's header: the folders it is in, then the module, type and
//! function (`outline`) the line looked at is in. Each lists what is beside it, to go there.

use super::{Effect, Model, PaneId};
use crate::caret::Caret;
use crate::model::Kind;
use crate::outline::Outline;
use crate::review::File;
use crate::row_menu::{Item, MenuOf};
use crate::vim_edit;

/// Why a client may not use them: they move the user's caret, and list the file's own names.
pub const USERS_ALONE: &str = "a file's breadcrumbs are the user's alone";

/// The breadcrumbs of a file pane, by place: its folders, then its parts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Crumbs {
    /// Its folders from its checkout's top: `crates`, `app`, `src`.
    pub dirs: Vec<String>,
    /// Its folders list the other changed files: it is of a review.
    pub lists: bool,
    /// Each part's words: `impl Store`, `fn take`; last `…`, where more is inside.
    pub parts: Vec<String>,
}

impl Model {
    /// What the shell read of the parts of viewer `pane`'s file: as it is, and (a diff's) as it was.
    pub(super) fn viewer_outline(&mut self, pane: PaneId, of: std::sync::Arc<[Outline; 2]>) {
        if let Some(view) = self.viewers.get_mut(&pane) {
            view.outline = of;
        }
        if pane == super::rail_review::RAIL {
            self.rail_outlined();
        }
    }

    pub fn crumbs(&self, pane: PaneId) -> Crumbs {
        let Some((rel, lists)) = self.crumb_path(pane) else { return Crumbs::default() };
        let dirs = rel.rsplit_once('/').map(|(dirs, _)| dirs.split('/').map(str::to_string).collect());
        let mut parts = Vec::new();
        if let Some((outline, on)) = self.crumb_parts(pane) {
            let word = |n: &usize| outline.get(*n).map(|part| format!("{} {}", part.kind, part.name));
            parts.extend(on.iter().filter_map(word));
            parts.extend((!outline.within(on.last().copied()).is_empty()).then(|| "…".to_string()));
        }
        Crumbs { dirs: dirs.unwrap_or_default(), lists, parts }
    }

    /// File `pane`'s path from its checkout's top (outside any: its name), and whether it is of a review.
    fn crumb_path(&self, pane: PaneId) -> Option<(&str, bool)> {
        let Kind::File { path } = &self.pane(pane)?.kind else { return None };
        let view = self.viewers.get(&pane)?;
        let root = view.base.as_ref().map(|base| base.root.as_str()).or(self.checkout_at(path));
        let rel = root.and_then(|root| path.strip_prefix(root.trim_end_matches('/')));
        let name = path.rsplit('/').next().unwrap_or(path);
        let rel = rel.map_or(name, |rel| rel.trim_start_matches('/'));
        Some((rel, matches!(self.review_shown(pane), Some((_, Some(_))))))
    }

    /// The outline of the page viewer `pane` shows.
    fn crumb_outline(&self, pane: PaneId) -> Option<&Outline> {
        self.viewers.get(&pane).map(|view| &view.outline[usize::from(view.before)])
    }

    /// That outline, and the parts of it the line looked at is in, the outermost first.
    pub(super) fn crumb_parts(&self, pane: PaneId) -> Option<(&Outline, Vec<usize>)> {
        let view = self.viewers.get(&pane)?;
        let outline = self.crumb_outline(pane)?;
        // The caret's line; out of sight, the first on show.
        let caret = view.caret.as_ref().zip(self.viewer_buffer(pane)).map(|(c, b)| b.line_of(c.head) as u32);
        let caret = caret.or(view.select.map(|[_, cursor]| cursor)).or(view.change);
        let on = |row: &u32| (view.top..view.top + view.page.max(1)).contains(&view.insets.shown(*row));
        let row = caret.filter(on).unwrap_or(view.insets.row(view.top));
        (!outline.is_empty()).then(|| (outline, outline.around(row)))
    }

    /// What the breadcrumb at `at` of file `pane` lists: a folder's changed files, a part and those beside it.
    pub(crate) fn crumb_items(&self, pane: PaneId, at: u16) -> Vec<Item> {
        let (at, crumbs) = (usize::from(at), self.crumbs(pane));
        let Some(part) = at.checked_sub(crumbs.dirs.len()) else {
            let under = format!("{}/", crumbs.dirs[..=at].join("/"));
            let files = self.crumb_files(pane).iter().enumerate();
            let inside = files.filter(|(_, file)| crumbs.lists && file.path.starts_with(&under));
            return inside.map(|(n, _)| Item::CrumbFile(n as u16)).collect();
        };
        let Some((outline, on)) = self.crumb_parts(pane).filter(|_| part < crumbs.parts.len()) else {
            return Vec::new();
        };
        let up = part.checked_sub(1).and_then(|up| on.get(up)).copied();
        outline.within(up).into_iter().map(|n| Item::CrumbPart(n as u16)).collect()
    }

    fn crumb_files(&self, pane: PaneId) -> &[File] {
        let list = self.viewers.get(&pane).and_then(|view| self.reviews.get(&view.opener?));
        list.map_or(&[], |review| review.files())
    }

    /// The item of its list the breadcrumb at `at` is itself: the keys start there.
    pub(crate) fn crumb_on(&self, pane: PaneId, at: u16) -> Option<usize> {
        let rel = self.crumb_path(pane)?.0;
        let on = self.crumb_parts(pane).map(|(_, on)| on).unwrap_or_default();
        self.crumb_items(pane, at).iter().position(|item| match item {
            Item::CrumbFile(n) => self.crumb_files(pane).get(usize::from(*n)).is_some_and(|file| file.path == rel),
            Item::CrumbPart(n) => on.contains(&usize::from(*n)),
            _ => false,
        })
    }

    /// An item's words: `fn take  +3 −1`; a file's path under the folder. Drawn, never in the state.
    pub(crate) fn crumb_label(&self, pane: PaneId, at: u16, item: Item) -> String {
        let (words, [added, removed]) = match item {
            Item::CrumbFile(n) => {
                let Some(file) = self.crumb_files(pane).get(usize::from(n)) else { return String::new() };
                let under = file.path.splitn(usize::from(at) + 2, '/').last().unwrap_or_default();
                (under.to_string(), [file.added, file.removed])
            }
            Item::CrumbPart(n) => {
                let Some(part) = self.crumb_outline(pane).and_then(|outline| outline.get(usize::from(n))) else {
                    return String::new();
                };
                (format!("{} {}", part.kind, part.name), part.changed)
            }
            _ => return String::new(),
        };
        let sum = |sign: char, n: u32| if n > 0 { format!("  {sign}{n}") } else { String::new() };
        format!("{words}{}{}", sum('+', added), sum('−', removed))
    }

    /// `gs`: the list of the innermost breadcrumb open, the keys in it.
    pub(super) fn crumbs_ask(&mut self, pane: PaneId, effects: &mut Vec<Effect>) {
        let crumbs = self.crumbs(pane);
        // The innermost part's; `…` where none is around the line.
        let on = self.crumb_parts(pane).map_or(0, |(_, on)| on.len().max(1));
        if on > 0 || (crumbs.lists && !crumbs.dirs.is_empty()) {
            let last = (crumbs.dirs.len() + on).saturating_sub(1);
            effects.push(Effect::MenuOpen { row: MenuOf::Crumb(pane, last as u16) });
        }
    }

    /// `key` is a diff's `gs`: the user's alone. (A file typed into: `edit_keyed`.)
    pub(super) fn crumbs_keyed(&self, key: &str) -> bool {
        // The rail's diff has no breadcrumbs.
        let id = self.keyboard_viewer().filter(|id| *id != super::rail_review::RAIL);
        let view = id.and_then(|id| self.viewers.get(&id));
        key == "s" && view.is_some_and(|view| view.diff && view.pending.after_g())
    }

    /// An item of a breadcrumb's list taken: its file's diff opens, or its first line is gone to.
    pub(crate) fn crumb_go(&mut self, pane: PaneId, item: Item, effects: &mut Vec<Effect>) {
        match item {
            Item::CrumbFile(n) => {
                let path = self.crumb_files(pane).get(usize::from(n)).map(|file| file.path.clone());
                let list = self.review_shown(pane).map(|(list, _)| list);
                if let (Some(list), Some(path)) = (list, path) {
                    self.review_pick(list, &path, effects);
                }
            }
            Item::CrumbPart(n) => {
                let part = self.crumb_outline(pane).and_then(|outline| outline.get(usize::from(n)));
                if let Some(row) = part.map(|part| part.at) {
                    // In moved code folded: open, that row staying where it is.
                    if let Some(view) = self.viewers.get_mut(&pane)
                        && let Some(n) = view.moved().iter().position(|m| (m.rows[0]..=m.rows[1]).contains(&row))
                        && view.moved_folded.remove(&n)
                    {
                        view.hold = Some(row);
                        self.settle_folds(effects);
                    }
                    self.row_go(pane, row, effects);
                }
            }
            _ => {}
        }
    }

    /// Row `row` of viewer `pane` gone to: the caret there, or a diff's keys start there; in view, `CONTEXT`
    /// rows under the top if it was not.
    pub(super) fn row_go(&mut self, pane: PaneId, row: u32, effects: &mut Vec<Effect>) {
        let head = self.viewer_buffer(pane).map(|buffer| vim_edit::first_non_blank(buffer, row as usize));
        self.vim_goes(pane, head);
        self.head_go(pane, row, head, effects);
    }

    /// As `row_go`, to byte `head` of it; `jump`: vim's ⌃O comes back.
    pub(super) fn caret_go(&mut self, pane: PaneId, row: u32, head: usize, jump: bool, effects: &mut Vec<Effect>) {
        if jump {
            self.vim_goes(pane, Some(head));
        } else {
            self.vim_escape(pane);
        }
        self.head_go(pane, row, Some(head), effects);
    }

    fn head_go(&mut self, pane: PaneId, row: u32, head: Option<usize>, effects: &mut Vec<Effect>) {
        if let Some((_, doc)) = self.view_doc(pane) {
            doc.after = None;
        }
        let Some(view) = self.viewers.get_mut(&pane) else { return };
        view.drop_typed();
        (view.select, view.thread, view.past) = (None, None, None);
        match (&mut view.caret, head) {
            (Some(caret), Some(head)) => {
                *caret = Caret::at(head);
            }
            _ => view.change = Some(row),
        }
        // Folded there: open, that row staying where it is, before the view is moved by its rows.
        let folded = view.stretches().iter().position(|[first, last]| (first..=last).contains(&&row));
        if folded.is_some_and(|n| view.folded.remove(&n)) {
            view.hold = Some(row);
            self.settle_folds(effects);
        }
        let Some(view) = self.viewers.get_mut(&pane) else { return };
        let clear = view.top.saturating_add(crate::viewer::CONTEXT)..view.top.saturating_add(view.clear());
        if !clear.contains(&view.insets.shown(row)) {
            effects.extend(view.lead(row).map(|top| Effect::ViewerScroll { pane, top }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};
    use crate::row_menu::crumb_key;
    use crate::viewer::Read;

    /// A diff of 60 rows, changed at 13 and 45, 20 on show from 10: `mod a` (0 to 40) with `fn b` (12 to 20)
    /// and `fn c` (30 to 38), then `fn d` (42 to 50).
    fn opened() -> (Model, PaneId) {
        let mut m = Model::default();
        m.update(Action::OpenDiff { path: "/r/a.rs".into(), beside: None });
        let id = m.focused.unwrap_or_default();
        let folds = vec![[0, 9], [17, 41], [49, 59]];
        let read = Read::Diff {
            rows: 60,
            hunks: vec![13, 45],
            ends: vec![],
            added: 2,
            removed: 0,
            cut: false,
            gone: false,
            folds,
            moved: vec![],
        };
        m.update(Action::ViewerRead { pane: id, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        m.update(Action::ViewerScrolled { pane: id, top: 10, most: 40, page: 20 }.sent_by(Origin::System));
        let mut outline = Outline::default();
        let module = outline.push("mod", "a".into(), [0, 40], None);
        outline.push("fn", "b".into(), [12, 20], Some(module));
        outline.push("fn", "c".into(), [30, 38], Some(module));
        outline.push("fn", "d".into(), [42, 50], None);
        let of = std::sync::Arc::new([outline, Outline::default()]);
        m.update(Action::ViewerOutline { pane: id, of }.sent_by(Origin::System));
        (m, id)
    }

    fn keys(m: &mut Model, keys: &[&str]) -> Vec<Effect> {
        keys.iter().flat_map(|key| m.update(Action::ViewerKey { key: key.to_string() })).collect()
    }

    /// The list of the breadcrumb at `at` opened by keys, as the shell does.
    fn open(m: &mut Model, pane: PaneId, at: u16) -> Vec<String> {
        m.update(Action::RowMenu { row: MenuOf::Crumb(pane, at), dots: None, keys: true }.sent_by(Origin::User));
        let items = m.row_menu().map(|(_, items)| items.to_vec()).unwrap_or_default();
        items.iter().map(|item| m.menu_label(*item)).collect()
    }

    #[test]
    fn the_breadcrumbs_say_what_the_line_looked_at_is_in() {
        let (mut m, id) = opened();
        assert_eq!(m.crumbs(id).parts, ["mod a", "fn b"], "the first change's line");
        keys(&mut m, &["]", "c"]);
        assert_eq!(m.crumbs(id).parts, ["fn d"]);
        // In the module, in none of its functions: more is inside.
        keys(&mut m, &["g", "g"]);
        assert_eq!(m.crumbs(id).parts, ["mod a", "…"]);
        // The file as it was has no part.
        keys(&mut m, &["g", "b"]);
        assert_eq!(m.crumbs(id).parts, Vec::<String>::new());
    }

    /// `gs` opens the innermost one's list, on itself; `h` `l` go along the path; ↵ goes to the part.
    #[test]
    fn gs_lists_the_parts_beside_and_enter_goes_to_one() {
        let (mut m, id) = opened();
        assert_eq!(keys(&mut m, &["g", "s"]), [Effect::MenuOpen { row: MenuOf::Crumb(id, 1) }]);
        assert_eq!(open(&mut m, id, 1), ["fn b", "fn c"]);
        assert_eq!(m.row_menu().and_then(|(menu, _)| menu.selected), Some(0));
        let along = |at| Action::RowMenu { row: MenuOf::Crumb(id, at), dots: None, keys: true };
        assert_eq!((crumb_key(id, 1, "h"), crumb_key(id, 0, "l")), (along(0), along(1)));
        assert_eq!(open(&mut m, id, 0), ["mod a", "fn d"]);
        open(&mut m, id, 1);
        m.update(crumb_key(id, 1, "j").sent_by(Origin::User));
        m.update(Action::RowMenuChoose { index: None }.sent_by(Origin::User));
        assert!(m.row_menu().is_none());
        // Row 30, past those with room: a few lines over it.
        assert_eq!(m.viewer(id).map(|v| (v.change, v.top)), Some((Some(30), 27)));
        assert_eq!(m.crumbs(id).parts, ["mod a", "fn c"]);
    }

    /// The change just under those on show is not looked at: the first row on show is.
    #[test]
    fn a_change_out_of_sight_is_not_the_line_looked_at() {
        let (mut m, id) = opened();
        keys(&mut m, &["]", "c"]);
        m.update(Action::ViewerScrolled { pane: id, top: 25, most: 40, page: 20 }.sent_by(Origin::User));
        assert_eq!(m.crumbs(id).parts, ["mod a", "…"]);
    }

    #[test]
    fn a_part_folded_away_opens_when_gone_to() {
        let (mut m, id) = opened();
        keys(&mut m, &["z", "M"]);
        open(&mut m, id, 1);
        let effects = m.update(Action::RowMenuChoose { index: Some(1) }.sent_by(Origin::User));
        let view = m.viewer(id).unwrap();
        for effect in effects {
            assert!(
                !matches!(effect, Effect::ViewerScroll { top, .. } if top != view.top),
                "{effect:?}, at {}",
                view.top
            );
        }
        assert_eq!(view.insets.folds(), [[0, 9], [49, 59]]);
        let at = view.insets.shown(30);
        assert!((view.top..view.top + view.page).contains(&at), "row 30 at {at}, {} at the top", view.top);
    }

    /// Code that left is folded at first: going to a function in it opens it.
    #[test]
    fn a_part_in_moved_code_folded_opens_when_gone_to() {
        let (mut m, id) = opened();
        let half = crate::moves::Moved {
            rows: [28, 40],
            away: true,
            at: 28,
            lines: 13,
            edited: 0,
            line: 28,
            to: 1,
            file: None,
            from: None,
            name: None,
        };
        let read = Read::Diff {
            rows: 60,
            hunks: vec![13, 28],
            ends: vec![],
            added: 2,
            removed: 13,
            cut: false,
            gone: false,
            folds: vec![],
            moved: vec![half],
        };
        m.update(Action::ViewerRead { pane: id, path: "/r/a.rs".into(), read }.sent_by(Origin::System));
        assert_eq!(m.viewer(id).map(|v| v.insets.folds().to_vec()), Some(vec![[28, 40]]));
        keys(&mut m, &["g", "g", "]", "c"]);
        open(&mut m, id, 1);
        m.update(Action::RowMenuChoose { index: Some(1) }.sent_by(Origin::User));
        let view = m.viewer(id).unwrap();
        assert_eq!((view.change, view.insets.folds().len()), (Some(30), 0));
    }

    /// They list the file's own names and move the user's caret: a client opens and takes none.
    #[test]
    fn a_client_neither_opens_nor_takes_a_breadcrumb() {
        let (mut m, id) = opened();
        let row = Action::RowMenu { row: MenuOf::Crumb(id, 1), dots: None, keys: true };
        m.update(row.sent_by(Origin::Socket));
        assert!(m.row_menu().is_none());
        m.update(Action::ViewerKey { key: "g".into() }.sent_by(Origin::Socket));
        let said = m.update(Action::ViewerKey { key: "s".into() }.sent_by(Origin::Socket));
        assert!(!said.iter().any(|effect| matches!(effect, Effect::MenuOpen { .. })), "{said:?}");
        open(&mut m, id, 1);
        m.update(Action::RowMenuChoose { index: Some(1) }.sent_by(Origin::Socket));
        assert_eq!((m.row_menu().is_some(), m.viewer(id).and_then(|v| v.change)), (true, Some(13)));
    }
}
