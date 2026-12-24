//! The accessibility inspector is a pane beside the one it reads,
//! not the drawer's (`docs/ai/pane-tabs.md`, stage 7b').

use super::{Axis, Effect, Kind, Model, PaneId};

impl Model {
    /// After every step: while the inspector is open, one pane shows it, beside its pane; closed,
    /// none does. Closing that pane closes the inspector (`close_pane`).
    pub(crate) fn settle_inspector_pane(&mut self, zooms: bool, effects: &mut Vec<Effect>) {
        let of = self.inspector.as_ref().map(|inspector| inspector.pane);
        let shown: Vec<(PaneId, PaneId)> = self
            .panes
            .iter()
            .filter_map(|p| match p.kind {
                Kind::Inspector { of } => Some((p.id, of)),
                _ => None,
            })
            .collect();
        // Another pane's inspector, or none open: its pane goes. The inspector stays (moved); only
        // the user's close of its pane closes it.
        let kept = self.inspector.take();
        for (id, _) in shown.iter().filter(|(_, at)| Some(*at) != of) {
            self.close_pane(*id, effects);
        }
        self.inspector = kept;
        let new = of.filter(|of| !shown.iter().any(|(_, at)| at == of));
        // Beside its pane, in the layout on show: a background workspace's waits until shown.
        let on_show = |of: &PaneId| self.layout.as_ref().is_some_and(|layout| layout.leaves().contains(of));
        // Nor while the user types in the chat, e.g. a client's focus put its pane on show: it would take
        // their keys (seed 135). Opened from there, the chat has given them up by now.
        let typing = self.talk.as_ref().is_some_and(|talk| talk.keys);
        // Nor in the overview or on the way in or out, which make no pane: at the first step after (seed 65).
        let zoomed = zooms || self.zoom.is_some();
        let Some(of) = new.filter(on_show).filter(|_| !typing && !zoomed) else { return };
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
    use crate::features::Features;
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
        m.update(Action::SetFeatures { features: Features::all() });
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
    }

    /// Its pane follows the inspector (moved, never closed by it), takes no keys from a live app,
    /// and is a pane to ← and →; a client's split makes no second.
    #[test]
    fn with_tabs_in_panes_the_inspector_pane_follows_its_inspector_and_the_keys() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all() });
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

    /// The inspector's pane kept behind a tab of its own: filtering it takes no keys from the
    /// pane on show (xreview, seed 124).
    #[test]
    fn with_tabs_in_panes_an_inspector_with_no_pane_on_show_takes_no_keys() {
        let mut m = Model::default();
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let pane = m.focused.unwrap_or_default();
        m.update(Action::InspectorOpen { pane, app: "Chat".into() });
        m.update(Action::PaneTabNew);
        assert!(inspectors(&m).is_empty(), "kept behind");
        m.update(Action::InspectorFilter { on: true });
        assert!(m.inspector.as_ref().is_some_and(|i| !i.filtering));
    }

    /// Its pane is marked from no path: the inspector is opened on its app's pane again (seed 231).
    #[test]
    fn with_tabs_in_panes_the_inspectors_pane_is_not_marked() {
        let mut m = Model::default();
        m.update(Action::SetFeatures { features: Features::all() });
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let pane = m.focused.unwrap_or_default();
        m.update(Action::InspectorOpen { pane, app: "Chat".into() });
        let shown = inspectors(&m).first().map(|(id, _)| *id);
        assert!(m.mark_refusal(MarkOf::Pane(shown)).is_some());
        m.update(Action::MarkAdd { of: MarkOf::Pane(shown), name: None, key: None, uid: "u".into(), cwds: Vec::new() });
        m.update(Action::MarkToggle { of: MarkOf::Pane(shown), uid: "v".into(), cwds: Vec::new() });
        assert!(m.marks.list.is_empty());
    }

    /// A conversation opened with the inspector's pane focused stacks over it (seed 124). The
    /// inspector stays open, its rows give the keys back.
    #[test]
    fn with_tabs_in_panes_a_conversation_over_the_inspectors_pane_takes_its_keys() {
        let mut m = Model::default();
        let assign = crate::tasks::Assign::default();
        m.update(Action::TaskAdd { title: "a".into(), priority: 1, state: State::Triaged, tab: None, assign });
        m.update(Action::Open { kind: Kind::Terminal, axis: Axis::Right, beside: None });
        let terminal = m.focused.unwrap_or_default();
        m.update(Action::InspectorOpen { pane: terminal, app: "Chat".into() });
        m.update(Action::TaskTalk { id: 1 });
        assert!(m.talk_pane(&Subject::Task(1)).is_some_and(|id| m.focused == Some(id)));
        assert!(m.panes.iter().any(|p| matches!(p.kind, Kind::Inspector { of } if of == terminal)));
        assert!(inspectors(&m).is_empty(), "its pane is on show");
        assert!(m.inspector.as_ref().is_some_and(|i| !i.filtering));
    }

    /// Zooming out ends the typing the inspector waited for: it opens once back, not in the overview (seed 65).
    #[test]
    fn an_inspector_that_waits_opens_after_the_overview() {
        let mut m = Model::default();
        let assign = crate::tasks::Assign::default();
        let user = |action: Action| action.sent_by(crate::model::Origin::User);
        m.update(user(Action::TaskAdd { title: "a".into(), priority: 1, state: State::Triaged, tab: None, assign }));
        m.update(user(Action::TaskTalk { id: 1 }));
        m.update(user(Action::TalkStart));
        let pane = m.focused.unwrap_or_default();
        m.update(user(Action::SpaceOpen { space: crate::model::Owner::Home }));
        m.update(user(Action::InspectorOpen { pane, app: "Chat".into() }));
        m.update(user(Action::TaskTalk { id: 1 }));
        for zoomed in [true, false] {
            m.update(user(Action::ZoomOut));
            assert_eq!((m.zoom.is_some(), inspectors(&m).len()), (zoomed, 0));
        }
        m.update(Action::Tick { now: 1 }.sent_by(crate::model::Origin::System));
        assert_eq!(inspectors(&m).len(), 1);
    }
}
