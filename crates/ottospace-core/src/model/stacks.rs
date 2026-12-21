//! Pane tabs (`pane_tabs`, `docs/ai/pane-tabs.md`): contents shown one at a time in one pane's
//! place. A layout leaf names the shown one; the others are in no layout, kept until shown again.

use super::{Action, Axis, Effect, Kind, Model, Owner, Pane, PaneId};
use crate::features::Feature;
use crate::layout::Node;

/// A pane's tabs, in order; `shown` is the one its layout leaf names. Two or more: a pane of one
/// content has no stack.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Stack {
    pub tabs: Vec<PaneId>,
    pub shown: PaneId,
}

impl Model {
    /// The stack `pane` is a tab of, if any.
    pub fn stack_of(&self, pane: PaneId) -> Option<&Stack> {
        self.stacks.iter().find(|stack| stack.tabs.contains(&pane))
    }

    /// The stack whose shown tab is `id`, the one its leaf names.
    pub fn stack_shown(&self, id: PaneId) -> Option<&Stack> {
        self.stacks.iter().find(|stack| stack.shown == id)
    }

    /// `pane` is a tab kept behind another: in no layout.
    pub fn stacked_behind(&self, pane: PaneId) -> bool {
        self.stack_of(pane).is_some_and(|stack| stack.shown != pane)
    }

    /// `leaves` and, after them, the tabs kept behind each: every content of a tab.
    pub(crate) fn with_stacked(&self, leaves: Vec<PaneId>) -> Vec<PaneId> {
        if self.stacks.is_empty() {
            return leaves;
        }
        let behind = leaves.iter().filter_map(|id| self.stack_shown(*id));
        let behind: Vec<PaneId> =
            behind.flat_map(|stack| stack.tabs.iter().filter(|id| **id != stack.shown)).copied().collect();
        leaves.into_iter().chain(behind).collect()
    }

    /// ⌘T: an empty content in the focused pane's place, the one there kept behind it. No pane
    /// on show: a first one. On Home: a new workspace, as without the flag.
    pub(crate) fn pane_tab_new(&mut self, effects: &mut Vec<Effect>) {
        let shown = self.layout.as_ref().map(|layout| layout.leaves()).unwrap_or_default();
        let at = self.focused.filter(|id| shown.contains(id));
        if *self.space() == Owner::Home {
            return self.act(Action::NewEmptyTab, effects);
        }
        let Some(at) = at else {
            self.open(Kind::Empty, Axis::Right, None, effects);
            return;
        };
        self.list = None;
        self.leave(effects);
        self.leave_visual(effects);
        self.next_id += 1;
        let id = self.next_id;
        self.panes.push(Pane { id, kind: Kind::Empty, cwd: None, fit: None, owned: false });
        self.stack_onto(at, id);
        effects.push(Effect::Opened(id));
    }

    /// Where `open_file`'s `tab` opens in tab `at`: `named`'s place, else the first pane drawn there
    /// showing a file or page (an agent's earlier summary). None, or the flag off: it splits.
    pub(crate) fn tab_target(&self, at: usize, named: Option<PaneId>) -> Option<PaneId> {
        if !self.features.on(Feature::PaneTabs) {
            return None;
        }
        let leaves = self.leaves_of(at);
        // A web pane on a local file (an agent's HTML) too.
        let file = |url: &str| crate::model::web::file_path(url).is_some();
        let shows = |id: &PaneId| match self.pane(*id).map(|p| &p.kind) {
            Some(Kind::File { .. } | Kind::Page { .. }) => true,
            Some(Kind::Web { url, .. }) => file(url),
            _ => false,
        };
        match named.map(|id| self.shown_of(id)) {
            Some(id) => leaves.contains(&id).then_some(id),
            None => leaves.into_iter().find(shows),
        }
    }

    /// A new pane of `kind` as a tab shown in leaf `at`'s place, in whichever tab holds it.
    pub(crate) fn open_tab(&mut self, at: PaneId, kind: Kind, effects: &mut Vec<Effect>) -> PaneId {
        // The keyboard on what goes behind leaves it, as `reveal`.
        if self.live == Some(at) {
            self.leave(effects);
        }
        if self.visual == Some(at) {
            self.leave_visual(effects);
        }
        self.next_id += 1;
        let id = self.next_id;
        self.panes.push(Pane { id, kind, cwd: None, fit: None, owned: false });
        self.stack_onto(at, id);
        effects.push(Effect::Opened(id));
        id
    }

    /// Joins `id`, in no layout, to the stack shown at leaf `at`, just after it, and shows it there.
    pub(crate) fn stack_onto(&mut self, at: PaneId, id: PaneId) {
        match self.stacks.iter_mut().find(|stack| stack.shown == at) {
            Some(stack) => {
                let after = stack.tabs.iter().position(|tab| *tab == at).map_or(stack.tabs.len(), |i| i + 1);
                stack.tabs.insert(after, id);
                stack.shown = id;
            }
            None => self.stacks.push(Stack { tabs: vec![at, id], shown: id }),
        }
        self.replace_leaf(at, id);
    }

    /// Shows `pane` in its stack's place if it is kept behind: the one shown there goes behind it.
    pub(crate) fn reveal(&mut self, pane: PaneId, effects: &mut Vec<Effect>) {
        let Some(stack) = self.stacks.iter_mut().find(|stack| stack.tabs.contains(&pane) && stack.shown != pane) else {
            return;
        };
        let was = std::mem::replace(&mut stack.shown, pane);
        // A live window or visual mode behind a tab would have the keyboard off screen.
        if self.live == Some(was) {
            self.leave(effects);
        }
        if self.visual == Some(was) {
            self.leave_visual(effects);
        }
        self.replace_leaf(was, pane);
    }

    /// Takes `pane` out of its stack: if it was shown, the tab after it (else before) takes its
    /// leaf. A stack left with one content is none.
    pub(crate) fn unstack(&mut self, pane: PaneId) {
        let Some(at) = self.stacks.iter().position(|stack| stack.tabs.contains(&pane)) else { return };
        let stack = &mut self.stacks[at];
        let i = stack.tabs.iter().position(|id| *id == pane).unwrap_or_default();
        stack.tabs.remove(i);
        let next = (stack.shown == pane).then(|| stack.tabs[i.min(stack.tabs.len() - 1)]);
        if let Some(next) = next {
            stack.shown = next;
        }
        if stack.tabs.len() < 2 {
            self.stacks.remove(at);
        }
        if let Some(next) = next {
            self.replace_leaf(pane, next);
        }
    }

    /// The focused pane's tab `delta` on (wrapping), or tab `index`, shown and focused.
    pub(crate) fn pane_tab_go(&mut self, delta: Option<i32>, index: usize, effects: &mut Vec<Effect>) {
        let Some(stack) = self.focused.and_then(|id| self.stack_shown(id)) else {
            return;
        };
        let to = match delta {
            Some(delta) => {
                let at = stack.tabs.iter().position(|id| *id == stack.shown).unwrap_or_default() as i64;
                stack.tabs.get((at + delta as i64).rem_euclid(stack.tabs.len() as i64) as usize)
            }
            None => stack.tabs.get(index),
        };
        if let Some(to) = to.copied() {
            self.focus(to, effects);
        }
    }

    /// Leaf `was` names `now` instead, in whichever tree holds it; focus there on `was` moves to `now`.
    fn replace_leaf(&mut self, was: PaneId, now: PaneId) {
        // `now` is in no tree: a swap puts it in `was`'s place.
        self.swap_panes(was, now);
    }

    /// `id`, or the tab its stack shows if it is kept behind: what a pane opened beside it is beside.
    pub(crate) fn shown_of(&self, id: PaneId) -> PaneId {
        self.stack_of(id).map_or(id, |stack| stack.shown)
    }

    /// Tabs in panes: a space has one layout. After every step, a space's other top-row tabs (an
    /// older file's, a workspace's, a tab's mark) fold behind its focused pane, in order; their
    /// splits go; their marks stand for the kept tab. The tab kept: the one on
    /// show, else the space's last, else the first that holds a pane.
    pub(crate) fn settle_one_layout(&mut self, effects: &mut Vec<Effect>) {
        if !self.features.on(Feature::PaneTabs) {
            return;
        }
        let mut folded = false;
        let spaces: Vec<Owner> =
            self.spaces.iter().map(|space| space.of.clone()).filter(|of| *of != Owner::Home).collect();
        for of in spaces {
            let tabs = self.space_tabs(&of);
            if tabs.len() < 2 {
                continue;
            }
            let leaves = Model::leaves_of;
            let last = self.spaces.iter().find(|space| space.of == of).and_then(|space| space.last);
            let holds = |m: &Model, at: &usize| !leaves(m, *at).is_empty();
            let on_show = tabs.iter().copied().find(|at| *at == self.active && holds(self, at));
            let kept = (on_show)
                .or_else(|| tabs.iter().copied().find(|at| Some(self.tabs[*at].id) == last && holds(self, at)))
                .or_else(|| tabs.iter().copied().find(|at| holds(self, at)))
                .unwrap_or(tabs[0]);
            // The tab on show empty (a new tab): the one kept is shown in its place. Not the user's
            // step: the chat typed in keeps the keys.
            if tabs.contains(&self.active) && kept != self.active {
                let keys = self.talk.as_ref().map(|talk| talk.keys);
                self.select_tab(kept, effects);
                if let (Some(talk), Some(keys)) = (&mut self.talk, keys) {
                    talk.keys = keys;
                }
            }
            let kept_id = self.tabs[kept].id;
            let shown = leaves(self, kept);
            let focused = if kept == self.active { self.focused } else { self.tabs[kept].focused };
            let target = focused.filter(|id| shown.contains(id)).or(shown.first().copied());
            let ids: Vec<u32> = tabs.iter().filter(|at| **at != kept).map(|at| self.tabs[*at].id).collect();
            for id in ids {
                let Some(at) = self.tabs.iter().position(|tab| tab.id == id) else { continue };
                // Each leaf, then the tabs kept behind it, in their stack's order: [3 behind 5, 4] is 5, 3, 4.
                let mut held = Vec::new();
                for leaf in leaves(self, at) {
                    match self.stacks.iter().position(|stack| stack.shown == leaf) {
                        Some(i) => held.extend(self.stacks.remove(i).tabs),
                        None => held.push(leaf),
                    }
                }
                // `target` is there whenever a tab holds a pane: the kept one holds one then.
                if let Some(target) = target {
                    held.into_iter().for_each(|pane| self.stack_behind(target, pane));
                }
                self.tabs.remove(at);
                self.active -= usize::from(at < self.active);
                self.unlinked.iter_mut().for_each(|(_, tabs, _)| tabs.retain(|tab| *tab != id));
                self.marks.retarget_tab(id, kept_id);
                folded = true;
            }
        }
        // What is on show changed after the step's slots were settled: once more.
        if folded {
            self.settle_slots(effects);
        }
    }

    /// A live window or visual mode no longer on show (folded behind a tab, its tab moved) would
    /// have the keyboard off screen: it leaves.
    pub(crate) fn settle_keys_on_show(&mut self, effects: &mut Vec<Effect>) {
        let shown = self.layout.as_ref().map(Node::leaves).unwrap_or_default();
        if self.live.is_some_and(|id| !shown.contains(&id)) {
            self.leave(effects);
        }
        if self.visual.is_some_and(|id| !shown.contains(&id)) {
            self.leave_visual(effects);
        }
        // Tabs in panes: no inspector pane on show (stacked behind, seed 124; not made yet, its
        // pane's workspace in the background): its rows give the keys back.
        let on = self.features.on(crate::features::Feature::PaneTabs);
        let hidden =
            on && !self.panes.iter().any(|p| matches!(p.kind, Kind::Inspector { .. }) && shown.contains(&p.id));
        if let Some(inspector) = self.inspector.as_mut().filter(|_| hidden) {
            inspector.filtering = false;
        }
    }

    /// Keeps `id` behind `at`, which stays on show: the last of its stack's tabs.
    pub(super) fn stack_behind(&mut self, at: PaneId, id: PaneId) {
        match self.stacks.iter_mut().find(|stack| stack.shown == at) {
            Some(stack) => stack.tabs.push(id),
            None => self.stacks.push(Stack { tabs: vec![at, id], shown: at }),
        }
    }

    /// The flag off: every tab kept behind is a pane of its own beside the one shown, as a split.
    pub(crate) fn unstack_all(&mut self) {
        for stack in std::mem::take(&mut self.stacks) {
            let trees = std::iter::once(&mut self.layout).chain(self.tabs.iter_mut().map(|tab| &mut tab.layout));
            let Some(tree) = trees.flatten().find(|tree| tree.leaves().contains(&stack.shown)) else { continue };
            // The shown first, then the rest in order, halved and halved again: 50 tabs nest 6 deep,
            // not 49 (a file keeps 48).
            let ids: Vec<PaneId> =
                std::iter::once(stack.shown).chain(stack.tabs.into_iter().filter(|id| *id != stack.shown)).collect();
            graft(tree, stack.shown, &mut Some(balanced(&ids, Axis::Right)));
        }
    }
}

/// `ids` as splits, each half the next axis's: as deep as their count's log.
fn balanced(ids: &[PaneId], axis: Axis) -> Node {
    let next = if axis == Axis::Right { Axis::Down } else { Axis::Right };
    match ids {
        [] | [_] => Node::Leaf(ids.first().copied().unwrap_or_default()),
        _ => {
            let half = ids.len() / 2;
            let (a, b) = (balanced(&ids[..half], next), balanced(&ids[half..], next));
            Node::Split { axis, ratio: half as f32 / ids.len() as f32, a: Box::new(a), b: Box::new(b) }
        }
    }
}

/// Puts `with` in leaf `at`'s place.
fn graft(tree: &mut Node, at: PaneId, with: &mut Option<Node>) {
    match tree {
        Node::Leaf(id) if *id == at => {
            if let Some(node) = with.take() {
                *tree = node;
            }
        }
        Node::Leaf(_) => {}
        Node::Split { a, b, .. } => {
            graft(a, at, with);
            graft(b, at, with);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::Features;
    use crate::layout::{Node, Zone};

    /// A fresh model, tabs in panes on.
    fn on() -> Model {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all() });
        m
    }

    /// Turned on, a workspace's second top-row tab folds behind the focused pane of the one on
    /// show: its panes in order, its split gone. The user's new tab is then one in a pane.
    #[test]
    fn a_spaces_other_tabs_fold_behind_its_focused_pane() {
        let mut m = Model::default();
        m.update(Action::NewTab);
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::NewTab);
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::SelectTab { index: m.tabs.iter().position(|tab| tab.layout.is_some()).unwrap_or_default() });
        m.update(Action::Focus { pane: 1 });
        assert_eq!(m.space_tabs(m.space()).len(), 2);
        m.update(Action::SetFeatures { features: Features::all() });
        assert_eq!((m.space_tabs(m.space()).len(), leaves(&m)), (1, vec![1, 2]));
        assert_eq!(m.stacks, [Stack { tabs: vec![1, 3, 4], shown: 1 }]);
        m.update(Action::NewTab);
        assert_eq!((m.space_tabs(m.space()).len(), m.stacks[0].shown), (1, 5));
        // A client's too: a tab its next request finds, not one folded away.
        m.update(Action::NewTab.sent_by(crate::model::Origin::Socket));
        assert_eq!((m.space_tabs(m.space()).len(), m.stacks[0].shown), (1, 6));
    }

    #[test]
    fn a_folded_tab_keeps_its_order_and_its_mark_selects_the_kept_tab() {
        let mut m = Model::default();
        m.update(Action::NewTab);
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        let first = m.tabs[m.active].id;
        m.update(Action::NewTab);
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        // Tab 2: 2 and 3 side by side, 4 behind 3 and 5 behind 2, 2 shown first: [2, 5], [3, 4].
        m.stacks = vec![Stack { tabs: vec![5, 2], shown: 2 }, Stack { tabs: vec![3, 4], shown: 3 }];
        m.panes.extend([4, 5].map(|id| Pane { id, kind: Kind::Terminal, cwd: None, fit: None, owned: false }));
        m.next_id = 5;
        let second = m.tabs[m.active].id;
        let (name, key, cwds) = (None, None, Vec::new());
        m.update(Action::MarkAdd { of: crate::marks::MarkOf::Tab(Some(second)), name, key, uid: "u900".into(), cwds });
        m.update(Action::SelectTab { index: m.tabs.iter().position(|tab| tab.id == first).unwrap_or_default() });
        m.update(Action::SetFeatures { features: Features::all() });
        assert_eq!(m.stacks, [Stack { tabs: vec![1, 5, 2, 3, 4], shown: 1 }]);
        assert_eq!(m.marks.list.iter().map(|mark| mark.live).collect::<Vec<_>>(), [Some(first)]);
    }

    /// A workspace of two terminals, 1 and 2, 2 focused.
    fn two() -> Model {
        let mut m = on();
        m.update(Action::NewTab);
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        assert_eq!((m.layout.as_ref().map(Node::leaves), m.focused), (Some(vec![1, 2]), Some(2)));
        m
    }

    fn leaves(m: &Model) -> Vec<PaneId> {
        m.layout.as_ref().map(Node::leaves).unwrap_or_default()
    }

    #[test]
    fn a_new_tab_takes_the_panes_place_and_keeps_what_was_there_behind_it() {
        let mut m = two();
        assert_eq!(m.update(Action::PaneTabNew), [Effect::Opened(3)]);
        assert_eq!(
            (leaves(&m), m.focused, m.stack_of(3)),
            (vec![1, 3], Some(3), Some(&Stack { tabs: vec![2, 3], shown: 3 }))
        );
        // The tab keys step round it, and ⌘1–9 pick.
        m.update(Action::PaneTabStep { delta: 1 });
        assert_eq!((leaves(&m), m.focused), (vec![1, 2], Some(2)));
        m.update(Action::PaneTabNew);
        assert_eq!(m.stack_of(4).map(|s| s.tabs.clone()), Some(vec![2, 4, 3]), "just after the shown one");
        m.update(Action::PaneTabAt { index: 2 });
        assert_eq!((leaves(&m), m.focused), (vec![1, 3], Some(3)));
        m.update(Action::PaneTabAt { index: 7 });
        assert_eq!(m.focused, Some(3), "no such tab");
        // Every content is in the tab: it is listed, and closing the tab closes it.
        assert_eq!(m.tab_panes()[m.active], [1, 3, 2, 4]);
    }

    #[test]
    fn closing_the_shown_tab_shows_the_next_and_a_last_one_is_a_plain_pane() {
        let mut m = two();
        m.update(Action::PaneTabNew);
        m.update(Action::PaneTabNew);
        m.update(Action::PaneTabAt { index: 1 });
        m.update(Action::Close { pane: None });
        assert_eq!(
            (leaves(&m), m.focused, m.stack_of(4).map(|s| s.tabs.clone())),
            (vec![1, 4], Some(4), Some(vec![2, 4]))
        );
        m.update(Action::Close { pane: None });
        assert_eq!((leaves(&m), m.focused, m.stacks.is_empty()), (vec![1, 2], Some(2), true));
        // A tab kept behind closes without showing.
        m.update(Action::PaneTabNew);
        m.update(Action::Close { pane: Some(2) });
        assert_eq!((leaves(&m), m.stacks.is_empty(), m.pane(2).is_none()), (vec![1, 5], true, true));
    }

    #[test]
    fn closing_a_workspace_tab_closes_the_tabs_kept_behind_too() {
        let mut m = two();
        m.update(Action::PaneTabNew);
        let effects = m.update(Action::CloseTab { index: None });
        let closed: Vec<PaneId> =
            effects.iter().filter_map(|e| if let Effect::Closed(p) = e { Some(p.id) } else { None }).collect();
        assert_eq!((closed, m.panes.len(), m.stacks.is_empty()), (vec![1, 3, 2], 0, true));
    }

    #[test]
    fn focusing_a_tab_kept_behind_shows_it_and_parks_the_live_one() {
        let mut m = two();
        let app = Kind::App { window: 9, title: "w".into(), bundle: None, name: "app".into() };
        m.update(Action::Open { kind: app, axis: Axis::Right, beside: None });
        m.update(Action::Enter { pane: 3 });
        m.update(Action::PaneTabNew);
        m.update(Action::PaneTabStep { delta: -1 });
        assert_eq!(m.live, None, "the new tab took the keyboard back");
        m.update(Action::Enter { pane: 3 });
        let effects = m.update(Action::Focus { pane: 4 });
        assert_eq!((leaves(&m), m.live, effects.contains(&Effect::Parked(3))), (vec![1, 2, 4], None, true));
    }

    #[test]
    fn a_drop_on_the_centre_joins_the_panes_tabs_and_an_edge_takes_it_out() {
        let mut m = two();
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::DropPane { source: 1, target: 2, zone: Zone::Center });
        assert_eq!(
            (leaves(&m), m.focused, m.stack_of(1).cloned()),
            (vec![1, 3], Some(1), Some(Stack { tabs: vec![2, 1], shown: 1 }))
        );
        // Dragged out to an edge, its next tab takes its place.
        m.update(Action::DropPane { source: 1, target: 3, zone: Zone::Bottom });
        assert_eq!((leaves(&m), m.stacks.is_empty()), (vec![2, 3, 1], true));
        // Nothing lands on a tab kept behind.
        m.update(Action::PaneTabNew);
        m.update(Action::DropPane { source: 2, target: 1, zone: Zone::Center });
        assert_eq!((leaves(&m), m.stack_of(2).is_none()), (vec![2, 3, 4], true));
    }

    #[test]
    fn a_new_tab_alone_on_show_is_a_lone_empty_place_d_fills() {
        let mut m = on();
        m.update(Action::NewTab);
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        m.update(Action::PaneTabNew);
        assert!(m.lone_empty(2), "1 is kept behind: 2 is alone on show");
        m.update(Action::Split { axis: Axis::Right, kind: Kind::Terminal });
        assert_eq!((leaves(&m), m.pane(2).map(|p| p.kind.clone())), (vec![2], Some(Kind::Terminal)));
    }

    #[test]
    fn a_window_beside_a_tab_kept_behind_joins_its_stacks_place_in_its_tab() {
        let mut m = two();
        m.update(Action::PaneTabNew);
        // Home on show: the workspace's tab is in the background.
        m.update(Action::SpaceOpen { space: crate::model::spaces::Owner::Home });
        let app = Kind::App { window: 9, title: "w".into(), bundle: None, name: "app".into() };
        m.update(Action::Adopt { kind: app, beside: Some(2), seen: None });
        let at = m.tabs.iter().position(|tab| Some(tab.id) == m.tab_of(1)).unwrap_or_default();
        assert_eq!((leaves(&m), m.tab_leaves()[at].clone()), (vec![], vec![1, 3, 4]));
    }

    #[test]
    fn on_home_a_new_tab_is_a_workspace_and_with_the_flag_off_none_is_made() {
        let mut m = on();
        m.update(Action::PaneTabNew);
        assert_eq!((m.tabs.len(), leaves(&m)), (2, vec![1]));
        // Turned off, each tab kept behind is a split beside the one shown, focus where it was.
        let mut m = two();
        m.update(Action::PaneTabNew);
        m.update(Action::PaneTabNew);
        m.update(Action::SetFeatures { features: Features::all().with(Feature::PaneTabs, false) });
        assert_eq!((leaves(&m), m.focused, m.stacks.is_empty()), (vec![1, 4, 2, 3], Some(4), true));
        assert_eq!(m.update(Action::PaneTabNew), []);
    }
}
