//! Back and forward through the spaces visited (⌃-, ⌃⇧-), as a browser's: a new task's or a
//! bug report's workspace opens, and ⌃- is back where the user was.

use super::{Effect, Model, Owner};
use crate::row_menu::MenuOf;

/// How many places each way are kept: the back list's length.
pub(crate) const KEPT: usize = 10;

/// The spaces left, the nearest last. A space is in one list at most, never the one on show.
#[derive(Debug, Default)]
pub(crate) struct History {
    pub(crate) back: Vec<Owner>,
    pub(crate) forward: Vec<Owner>,
    /// This step went back or forward: the space left is not a new visit.
    travelled: bool,
}

impl Model {
    /// Where `steps` goes: back (negative) or forward that many places. None past either end.
    pub fn history_target(&self, steps: i32) -> Option<&Owner> {
        let list = if steps < 0 { &self.space_history.back } else { &self.space_history.forward };
        let n = steps.unsigned_abs() as usize;
        (n > 0 && n <= list.len()).then(|| &list[list.len() - n])
    }

    /// The spaces back, the nearest first: the ‹ button's list.
    pub fn history_back(&self) -> impl ExactSizeIterator<Item = &Owner> {
        self.space_history.back.iter().rev()
    }

    /// `SpaceHistory`: the places passed, and the one on show, move to the other list.
    pub(crate) fn travel(&mut self, steps: i32, effects: &mut Vec<Effect>) {
        let Some(to) = self.history_target(steps).cloned() else { return };
        let here = self.space().clone();
        self.space_history.travelled = true;
        let History { back, forward, .. } = &mut self.space_history;
        let (from, onto) = if steps < 0 { (back, forward) } else { (forward, back) };
        onto.push(here);
        while let Some(passed) = from.pop().filter(|of| *of != to) {
            onto.push(passed);
        }
        if let Some(at) = self.space_tab(&to) {
            self.select_tab(at, effects);
        }
    }

    /// After every step: a move to another space, not by `travel`, leaves `was` behind and
    /// forgets forward. Only spaces still on the row (or Home) are kept, each once.
    pub(crate) fn settle_history(&mut self, was: Owner) {
        let before = self.space_history.back.clone();
        let now = self.space().clone();
        if !std::mem::take(&mut self.space_history.travelled) && was != now {
            self.space_history.back.retain(|of| *of != was);
            self.space_history.back.push(was);
            self.space_history.forward.clear();
        }
        let spaces = &self.spaces;
        let shown = |of: &Owner| *of == Owner::Home || spaces.iter().any(|space| space.of == *of && !space.hidden);
        let keep = |of: &Owner| *of != now && shown(of);
        let History { back, forward, .. } = &mut self.space_history;
        back.retain(keep);
        forward.retain(|of| keep(of) && !back.contains(of));
        for list in [back, forward] {
            let over = list.len().saturating_sub(KEPT);
            list.drain(..over);
        }
        // ‹'s list names places by how far back: changed under it, it closes, never to land elsewhere.
        if self.space_history.back != before && self.row_menu.as_ref().is_some_and(|menu| menu.row == MenuOf::Back) {
            self.row_menu = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Action;

    /// Three workspaces visited a, b, c: back goes c→b→a, forward returns; a new visit forgets forward.
    #[test]
    fn back_and_forward_through_spaces_visited() {
        let mut m = Model::default();
        for uid in ["00000000000000e1", "00000000000000e2", "00000000000000e3"] {
            m.update(Action::WorkbookNew { uid: uid.into() });
        }
        let row: Vec<Owner> = m.shown_spaces().iter().map(|space| space.of.clone()).collect();
        let [a, b, c] = <[Owner; 3]>::try_from(row).expect("three workspaces");
        for index in 0..3 {
            m.update(Action::SpaceSelect { index });
        }
        assert_eq!(m.space(), &c);
        assert!(m.space_history.back.ends_with(&[a.clone(), b.clone()]));
        m.update(Action::SpaceHistory { steps: -1 });
        assert_eq!(m.space(), &b);
        // Forward to c, then two back: past b to a, both now ahead.
        m.update(Action::SpaceHistory { steps: 1 });
        assert_eq!(m.space(), &c);
        m.update(Action::SpaceHistory { steps: -2 });
        assert_eq!((m.space(), &m.space_history.forward), (&a, &vec![c.clone(), b.clone()]));
        m.update(Action::SpaceHistory { steps: 2 });
        assert_eq!(m.space(), &c);
        // Past the end: nothing moves.
        assert!(!m.changes_space(&Action::SpaceHistory { steps: 1 }));
        m.update(Action::SpaceHistory { steps: 1 });
        assert_eq!(m.space(), &c);
        // A new visit forgets forward; a hidden space drops out.
        m.update(Action::SpaceHistory { steps: -1 });
        m.update(Action::SpaceSelect { index: 0 });
        assert_eq!((m.space(), m.space_history.forward.is_empty()), (&a, true));
        m.update(Action::SpaceHide { index: Some(1) });
        assert!(!m.space_history.back.contains(&b));
    }

    /// The ‹ button's list names the spaces back, nearest first; an item goes that far back.
    #[test]
    fn the_back_list_names_the_spaces_back_and_goes_there() {
        use crate::row_menu::{Item, MenuOf};
        let mut m = Model::default();
        for uid in ["00000000000000e1", "00000000000000e2", "00000000000000e3"] {
            m.update(Action::WorkbookNew { uid: uid.into() });
        }
        for index in 0..3 {
            m.update(Action::SpaceSelect { index });
        }
        let row: Vec<Owner> = m.shown_spaces().iter().map(|space| space.of.clone()).collect();
        m.update(Action::RowMenu { row: MenuOf::Back, dots: None, keys: false });
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        assert_eq!(items[..2], [Item::Back(0), Item::Back(1)]);
        assert_eq!(m.menu_label(Item::Back(0)), m.space_title(&row[1]));
        m.update(Action::RowMenuChoose { index: Some(1) });
        assert_eq!((m.space(), m.row_menu().is_none()), (&row[0], true));
        assert_eq!(m.space_history.forward, [row[2].clone(), row[1].clone()]);
    }
}
