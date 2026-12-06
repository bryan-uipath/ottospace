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
        // Another pane's inspector, or none open: its pane goes.
        for (id, _) in shown.iter().filter(|(_, at)| Some(*at) != of) {
            self.close_pane(*id, effects);
        }
        let of = of.filter(|_| self.inspector.is_some());
        let Some(of) = of.filter(|of| !shown.iter().any(|(_, at)| at == of)) else { return };
        // The inspector stays open: closing the old pane closed it.
        let id = self.add(Kind::Inspector { of }, Some(of), Axis::Right);
        effects.push(Effect::Opened(id));
        // Focused, its rows take the keys, as the drawer's did.
        if let Some(inspector) = self.inspector.as_mut().filter(|_| self.focused == Some(id)) {
            inspector.filtering = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::features::{Feature, Features};
    use crate::model::{Action, Axis, Kind, Model, PaneId};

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
    }
}
