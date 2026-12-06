//! Tabs in panes (`pane_tabs`): the accessibility inspector is a pane beside the one it reads,
//! not the drawer's (`docs/ai/pane-tabs.md`, stage 7b').

use super::{Axis, Effect, Kind, Model, PaneId};
use crate::features::Feature;

impl Model {
    /// After every step: while the inspector is open, one pane shows it, beside its pane; closed,
    /// none does. Closing that pane closes the inspector (`close_pane`). The flag off: none.
    pub(crate) fn settle_inspector_pane(&mut self, effects: &mut Vec<Effect>) {
        let on = self.features.on(Feature::PaneTabs);
        let of = self.inspector.as_ref().map(|inspector| inspector.pane).filter(|_| on);
        let shown: Vec<(PaneId, PaneId)> = self
            .panes
            .iter()
            .filter_map(|p| match p.kind {
                Kind::Inspector { of } => Some((p.id, of)),
                _ => None,
            })
            .collect();
        // Another pane's inspector, or none open: its pane goes. The inspector stays (moved, or
        // the flag off: the drawer's again); only the user's close of its pane closes it.
        let kept = self.inspector.take();
        for (id, _) in shown.iter().filter(|(_, at)| Some(*at) != of) {
            self.close_pane(*id, effects);
        }
        self.inspector = kept;
        let new = of.filter(|of| !shown.iter().any(|(_, at)| at == of));
        // Beside its pane, in the layout on show: a background workspace's waits until shown.
        let on_show = |of: &PaneId| self.layout.as_ref().is_some_and(|layout| layout.leaves().contains(of));
        let Some(of) = new.filter(on_show) else { return };
        // As any new pane: a live app gives the keyboard back (`open`).
        let id = self.open(Kind::Inspector { of }, Axis::Right, Some(of), effects);
        // Focused, its rows take the keys, as the drawer's did.
        if let Some(inspector) = self.inspector.as_mut().filter(|_| self.focused == Some(id)) {
            inspector.filtering = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::features::{Feature, Features};
    use crate::layout::Dir;
    use crate::marks::MarkOf;
    use crate::model::{Action, Axis, Kind, Model, PaneId};
    use crate::talk::Subject;
    use crate::tasks::State;

    fn inspectors(m: &Model) -> Vec<(PaneId, PaneId)> {
        let shown = m.layout.as_ref().map(|layout| layout.leaves()).unwrap_or_default();
        let of = |id: &PaneId| match m.pane(*id).map(|p| &p.kind) {
            Some(Kind::Inspector { of }) => Some((*id, *of)),
            _ => None,
        };
        shown.iter().filter_map(of).collect()
    }

    #[test]
    fn with_tabs_in_panes_the_inspector_is_a_pane_beside_its_own_and_closing_it_closes_it() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all().with(Feature::PlaceBox, false) });
        let app = Kind::App { window: 7, title: "t".into(), bundle: None, name: "Chat".into() };
        m.update(Action::Open { kind: app, axis: Axis::Right, beside: None });
        let pane = m.focused.unwrap_or_default();
        let open = Action::InspectorOpen { pane, app: "Chat".into() };
        // Opened: a pane beside its own, focused, as a page's DevTools.
        m.update(open.clone());
        let shown = inspectors(&m);
        assert_eq!(shown.iter().map(|(_, of)| *of).collect::<Vec<_>>(), [pane]);
        assert_eq!(m.focused, shown.first().map(|(id, _)| *id));
        // Its pane closed: the inspector with it.
        m.update(Action::Close { pane: shown.first().map(|(id, _)| *id) });
        assert!(m.inspector.is_none() && inspectors(&m).is_empty());
        // Closed (its ×, Esc): its pane goes.
        m.update(open.clone());
        m.update(Action::InspectorClose);
        assert!(inspectors(&m).is_empty());
        // The flag off: no pane; the drawer shows it, as before.
        m.update(open);
        m.update(Action::SetFeatures { features: Features::all().with(Feature::PaneTabs, false) });
        m.update(Action::InspectorMove { delta: 1 });
        assert!(m.panes.iter().all(|p| !matches!(p.kind, Kind::Inspector { .. })));
        assert!(m.inspector.is_some(), "the flag off moves it to the drawer, open");
    }

    /// Its pane follows the inspector (moved, never closed by it), takes no keys from a live app,
    /// and is a pane to ← and →; a client's split makes no second.
    #[test]
    fn with_tabs_in_panes_the_inspector_pane_follows_its_inspector_and_the_keys() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all().with(Feature::PlaceBox, false) });
        let app = |window| Kind::App { window, title: "t".into(), bundle: None, name: "Chat".into() };
        m.update(Action::Open { kind: app(7), axis: Axis::Right, beside: None });
        let a = m.focused.unwrap_or_default();
        m.update(Action::Open { kind: app(8), axis: Axis::Right, beside: None });
        let b = m.focused.unwrap_or_default();
        // Live in A: the new pane takes the keyboard back.
        m.update(Action::Enter { pane: a });
        m.update(Action::InspectorOpen { pane: a, app: "Chat".into() });
        assert_eq!(m.live, None);
        let shown = inspectors(&m);
        let pane = shown.first().map(|(id, _)| *id).unwrap_or_default();
        assert_eq!(shown, [(pane, a)]);
        assert!(m.inspector.as_ref().is_some_and(|i| i.filtering));
        // ← from its filter: A, the filter's keys given back.
        m.update(Action::FocusDir { dir: Dir::Left });
        assert_eq!(m.focused, Some(a));
        assert!(m.inspector.as_ref().is_some_and(|i| !i.filtering));
        // Back on it: a row's click keeps the filter's keys.
        m.update(Action::FocusDir { dir: Dir::Right });
        assert_eq!(m.focused, Some(pane));
        m.update(Action::InspectorSelect { path: Some(vec![]) });
        assert!(m.inspector.as_ref().is_some_and(|i| i.filtering));
        // Moved to B: its pane with it, the inspector open.
        m.update(Action::InspectorOpen { pane: b, app: "Chat".into() });
        assert!(m.inspector.is_some());
        assert_eq!(inspectors(&m).iter().map(|(_, of)| *of).collect::<Vec<_>>(), [b]);
        // A split of its kind makes no second.
        m.update(Action::Split { axis: Axis::Down, kind: Kind::Inspector { of: b } });
        assert_eq!(inspectors(&m).len(), 1);
    }

    /// The flag turned on with the inspector's pane in a background workspace: none made yet, so
    /// filtering it takes no keys from the workspace on show (xreview).
    #[test]
    fn with_tabs_in_panes_an_inspector_with_no_pane_on_show_takes_no_keys() {
        let mut m = Model::default();
        let on = Features::all().with(Feature::PlaceBox, false);
        m.update(Action::SetFeatures { features: on.with(Feature::PaneTabs, false) });
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let pane = m.focused.unwrap_or_default();
        m.update(Action::InspectorOpen { pane, app: "Chat".into() });
        m.update(Action::NewTab);
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        m.update(Action::SetFeatures { features: on });
        m.update(Action::InspectorFilter { on: true });
        assert!(m.inspector.as_ref().is_some_and(|i| !i.filtering));
    }

    /// Its pane is marked from no path: the inspector is opened on its app's pane again (seed 231).
    #[test]
    fn with_tabs_in_panes_the_inspectors_pane_is_not_marked() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all().with(Feature::PlaceBox, false) });
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let pane = m.focused.unwrap_or_default();
        m.update(Action::InspectorOpen { pane, app: "Chat".into() });
        let shown = inspectors(&m).first().map(|(id, _)| *id);
        assert!(m.mark_refusal(MarkOf::Pane(shown)).is_some());
        m.update(Action::MarkAdd { of: MarkOf::Pane(shown), name: None, key: None, uid: "u".into(), cwds: Vec::new() });
        m.update(Action::MarkToggle { of: MarkOf::Pane(shown), uid: "v".into(), cwds: Vec::new() });
        assert!(m.marks.list.is_empty());
    }

    /// Tabs in panes turned on with the inspector and a conversation open in a workspace: the
    /// inspector's new pane is focused, then the conversation's stacks over it (seed 124). The
    /// inspector stays open, its rows give the keys back.
    #[test]
    fn with_tabs_in_panes_a_conversation_over_the_inspectors_pane_takes_its_keys() {
        let mut m = Model::default();
        let on = Features::all().with(Feature::PlaceBox, false);
        m.update(Action::SetFeatures { features: on.with(Feature::PaneTabs, false) });
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: "a".into(), priority: 1, state: State::Triaged, tab: None, assign });
        m.update(Action::TaskTalk { id: 1 });
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let terminal = m.focused.unwrap_or_default();
        m.update(Action::InspectorOpen { pane: terminal, app: "Chat".into() });
        m.update(Action::SetFeatures { features: on });
        assert!(m.talk_pane(&Subject::Task(1)).is_some_and(|id| m.focused == Some(id)));
        assert!(m.panes.iter().any(|p| matches!(p.kind, Kind::Inspector { of } if of == terminal)));
        assert!(inspectors(&m).is_empty(), "its pane is on show");
        assert!(m.inspector.as_ref().is_some_and(|i| !i.filtering));
    }
}
