//! The model's side of the extended accessibility mode (`crate::ax_mode`): which apps have a
//! reason, the checks and writes asked of the shell, and the user's click that turns one off.
//! Who may send each action is `Model::refusal`.

use std::collections::{BTreeMap, BTreeSet};

use super::{Action, Effect, Kind, Model, Origin, PaneId};
use crate::ax_mode::{self, App, By, Facts, Mode, Reason};
use crate::features::Feature;

impl Model {
    /// After every step (`origin`: whose it was; `sneak_was`: sneak mode was on before it): an
    /// app has a mode entry only while a reason holds. The user's own sneak entry on an app pane is
    /// its app's reason, while the mode lasts and the pane is there; a client's is none. A new
    /// reason asks whether the mode is on already; one gone writes off only what ottospace wrote.
    /// With the flag off there is none.
    pub(super) fn settle_ax_mode(&mut self, origin: Origin, sneak_was: bool, effects: &mut Vec<Effect>) {
        let app_panes: BTreeSet<PaneId> =
            self.panes.iter().filter(|pane| matches!(pane.kind, Kind::App { .. })).map(|pane| pane.id).collect();
        self.ax_mode.facts.retain(|pane, _| app_panes.contains(pane));
        let started = !sneak_was && self.sneak.is_some();
        if self.sneak.is_none() {
            self.ax_mode.sneak = None;
        } else if started && origin == Origin::User {
            self.ax_mode.sneak = self.focused.filter(|pane| app_panes.contains(pane));
        }
        self.ax_mode.sneak = self.ax_mode.sneak.filter(|pane| app_panes.contains(pane));
        let mut wanted: BTreeMap<i32, (String, Mode, Vec<Reason>)> = BTreeMap::new();
        if self.features.on(Feature::AxMode)
            && let Some(pane) = self.ax_mode.sneak
            && let Some(Facts { pid, family }) = self.ax_mode.facts.get(&pane).copied()
            && let Some(Kind::App { bundle, name, .. }) = self.pane(pane).map(|pane| &pane.kind)
            && let Some(mode) = ax_mode::profile(bundle.as_deref(), family)
        {
            wanted.insert(pid, (name.clone(), mode, vec![Reason::Sneak]));
        }
        let mut apps = Vec::new();
        for mut app in std::mem::take(&mut self.ax_mode.apps) {
            match wanted.remove(&app.pid) {
                Some((_, _, reasons)) => {
                    app.reasons = reasons;
                    apps.push(app);
                }
                // No reason left: off, if ottospace turned it on. A check on its way is dropped.
                None if app.ours() => effects.push(write(&app, false)),
                None => {}
            }
        }
        for (pid, (app, mode, reasons)) in wanted {
            let Mode { attribute, full_nodes, .. } = mode;
            effects.push(Effect::AxModeCheck { pid, attribute, full_nodes });
            apps.push(App { pid, app, by: By::Checking, filled: false, reasons, mode });
        }
        self.ax_mode.apps = apps;
    }

    pub(super) fn ax_mode_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::AxFacts { pane, pid, frameworks } => {
                if matches!(self.pane(pane).map(|pane| &pane.kind), Some(Kind::App { .. })) && pid > 0 {
                    let family = ax_mode::family(&frameworks);
                    self.ax_mode.facts.insert(pane, Facts { pid, family });
                }
            }
            Action::AxModeChecked { pid, already } => {
                let Some(app) = self.ax_mode.apps.iter_mut().find(|app| app.pid == pid) else { return };
                if app.by != By::Checking {
                    return;
                }
                // Already on, or not known: never ottospace's to write, on or off.
                if already {
                    app.by = By::Already;
                } else {
                    app.by = By::Ottospace;
                    effects.push(write(app, true));
                }
            }
            Action::AxModeFilled { pid, filled } => {
                if let Some(app) = self.ax_mode.apps.iter_mut().find(|app| app.pid == pid && app.ours()) {
                    app.filled = filled;
                }
            }
            // Its reason goes; the settle writes it off. The user's next sneak entry gives it again.
            Action::AxModeOff { pane } => {
                if self.ax_mode.of_pane(pane).is_some_and(|app| app.by != By::Already) {
                    self.ax_mode.sneak = None;
                }
            }
            _ => {}
        }
    }
}

fn write(app: &App, on: bool) -> Effect {
    let Mode { attribute, settle_ms, animates_moves, .. } = app.mode;
    Effect::AxModeWrite { pid: app.pid, attribute, on, settle_ms, animates_moves }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ax_mode::Attribute;
    use crate::features::Features;
    use crate::layout::Axis::Right;

    const SLACK: i32 = 501;

    fn electron() -> Vec<String> {
        vec!["Electron Framework.framework".into()]
    }

    fn app(window: u32, name: &str, bundle: &str) -> Kind {
        Kind::App { window, title: String::new(), bundle: Some(bundle.into()), name: name.into() }
    }

    /// A model with Slack in a pane, focused, and its facts from the shell.
    fn slack() -> (Model, PaneId) {
        let mut m = Model::default();
        m.update(Action::Open { kind: app(7, "Slack", "com.tinyspeck.slackmacgap"), axis: Right, beside: None });
        let pane = m.focused.unwrap_or_default();
        m.update(Action::AxFacts { pane, pid: SLACK, frameworks: electron() }.sent_by(Origin::System));
        (m, pane)
    }

    fn writes(effects: &[Effect]) -> Vec<(i32, bool)> {
        effects.iter().filter_map(|e| matches!(e, Effect::AxModeWrite { .. }).then_some(e)).map(on_off).collect()
    }

    fn on_off(effect: &Effect) -> (i32, bool) {
        match effect {
            Effect::AxModeWrite { pid, on, .. } => (*pid, *on),
            _ => (0, false),
        }
    }

    fn sneak(m: &mut Model, origin: Origin) -> Vec<Effect> {
        let frame = crate::ax::Frame { x: 0., y: 0., w: 20., h: 20. };
        let target = crate::ax::Target { frame, source: crate::ax::Source::Own { id: "c0".into() }, clip: None };
        m.update(Action::Sneak { targets: vec![target] }.sent_by(origin))
    }

    #[test]
    fn the_users_sneak_turns_the_mode_on_and_its_end_turns_it_off() {
        let (mut m, pane) = slack();
        let effects = sneak(&mut m, Origin::User);
        let check = Effect::AxModeCheck { pid: SLACK, attribute: Attribute::ManualAccessibility, full_nodes: 60 };
        assert!(effects.contains(&check), "{effects:?}");
        assert_eq!(m.ax_mode.of_pane(pane).map(|app| app.by), Some(By::Checking));
        let effects = m.update(Action::AxModeChecked { pid: SLACK, already: false }.sent_by(Origin::System));
        assert_eq!(writes(&effects), [(SLACK, true)]);
        m.update(Action::AxModeFilled { pid: SLACK, filled: true }.sent_by(Origin::System));
        assert_eq!(m.ax_mode.of_pane(pane).map(|app| (app.by, app.filled)), Some((By::Ottospace, true)));
        let state = serde_json::to_value(&m.ax_mode).unwrap_or_default();
        assert_eq!(state["apps"][0]["reasons"], serde_json::json!(["sneak"]));
        assert_eq!(
            (&state["apps"][0]["by"], &state["apps"][0]["pid"]),
            (&serde_json::json!("ottospace"), &serde_json::json!(SLACK))
        );
        assert_eq!(state["apps"][0]["app"], "Slack");
        // The mode ends: ottospace writes off what it wrote on, once.
        let effects = m.update(Action::LeaveSneak);
        assert_eq!((writes(&effects), m.ax_mode.apps.len()), (vec![(SLACK, false)], 0));
        assert_eq!(writes(&m.update(Action::LeaveSneak)), []);
    }

    #[test]
    fn a_mode_already_on_is_never_written_on_or_off() {
        let (mut m, pane) = slack();
        sneak(&mut m, Origin::User);
        let effects = m.update(Action::AxModeChecked { pid: SLACK, already: true }.sent_by(Origin::System));
        assert_eq!((writes(&effects), m.ax_mode.of_pane(pane).map(|app| app.by)), (vec![], Some(By::Already)));
        // The icon's click does nothing to it.
        m.update(Action::AxModeOff { pane });
        assert_eq!(writes(&m.update(Action::LeaveSneak)), []);
        // A late answer for an app with no reason left writes nothing either.
        assert_eq!(writes(&m.update(Action::AxModeChecked { pid: SLACK, already: false }.sent_by(Origin::System))), []);
    }

    #[test]
    fn a_clients_sneak_adds_no_reason_and_only_the_shell_says_facts() {
        let (mut m, pane) = slack();
        assert_eq!(sneak(&mut m, Origin::Socket).iter().filter(|e| matches!(e, Effect::AxModeCheck { .. })).count(), 0);
        assert!(m.sneak.is_some() && m.ax_mode.apps.is_empty());
        m.update(Action::LeaveSneak);
        // A client's facts or answers are refused: it cannot point a write at another process.
        for action in [
            Action::AxFacts { pane, pid: 9, frameworks: electron() },
            Action::AxModeChecked { pid: SLACK, already: false },
            Action::AxModeFilled { pid: SLACK, filled: true },
        ] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(ax_mode::SHELLS_ALONE));
            assert_eq!(m.refusal(&action, Origin::User), None, "the shell's own news comes as System");
        }
        assert_eq!(m.refusal(&Action::AxModeOff { pane }, Origin::Socket), Some(ax_mode::USERS_ALONE));
        assert_eq!(m.refusal(&Action::AxModeOff { pane }, Origin::System), Some(ax_mode::USERS_ALONE));
        m.update(Action::AxFacts { pane, pid: 9, frameworks: electron() }.sent_by(Origin::Socket));
        assert_eq!(m.ax_mode.facts.get(&pane).map(|facts| facts.pid), Some(SLACK));
    }

    #[test]
    fn the_icons_click_turns_it_off_until_the_next_sneak_entry() {
        let (mut m, pane) = slack();
        sneak(&mut m, Origin::User);
        m.update(Action::AxModeChecked { pid: SLACK, already: false }.sent_by(Origin::System));
        let effects = m.update(Action::AxModeOff { pane });
        assert_eq!((writes(&effects), m.ax_mode.apps.len()), (vec![(SLACK, false)], 0));
        // The user's next sneak entry asks again.
        m.update(Action::LeaveSneak);
        let effects = sneak(&mut m, Origin::User);
        assert!(effects.iter().any(|e| matches!(e, Effect::AxModeCheck { pid: SLACK, .. })));
    }

    #[test]
    fn its_panes_going_or_the_flag_off_turns_it_off() {
        let (mut m, pane) = slack();
        sneak(&mut m, Origin::User);
        m.update(Action::AxModeChecked { pid: SLACK, already: false }.sent_by(Origin::System));
        let effects = m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::Socket));
        assert_eq!((writes(&effects), m.ax_mode.facts.len()), (vec![(SLACK, false)], 0));
        let (mut m, _) = slack();
        sneak(&mut m, Origin::User);
        m.update(Action::AxModeChecked { pid: SLACK, already: false }.sent_by(Origin::System));
        let off = Features::from_settings(&[("ax_mode".to_string(), false)].into_iter().collect());
        let effects = m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!(writes(&effects), [(SLACK, false)]);
        // Off, the user's sneak asks nothing.
        m.update(Action::LeaveSneak);
        assert!(!sneak(&mut m, Origin::User).iter().any(|e| matches!(e, Effect::AxModeCheck { .. })));
    }

    #[test]
    fn an_app_with_nothing_to_write_gets_no_check() {
        let mut m = Model::default();
        for (window, name, bundle, frameworks) in
            [(8, "TextEdit", "com.apple.TextEdit", vec![]), (9, "Teams", "com.microsoft.teams2", electron())]
        {
            m.update(Action::Open { kind: app(window, name, bundle), axis: Right, beside: None });
            let pane = m.focused.unwrap_or_default();
            m.update(Action::AxFacts { pane, pid: window as i32, frameworks }.sent_by(Origin::System));
            let effects = sneak(&mut m, Origin::User);
            assert!(!effects.iter().any(|e| matches!(e, Effect::AxModeCheck { .. })), "{name}");
            m.update(Action::LeaveSneak);
        }
    }

    #[test]
    fn a_chromium_write_says_its_moves_animate() {
        let mut m = Model::default();
        m.update(Action::Open { kind: app(3, "Google Chrome", "com.google.Chrome"), axis: Right, beside: None });
        let pane = m.focused.unwrap_or_default();
        let frameworks = vec!["Google Chrome Framework.framework".to_string()];
        m.update(Action::AxFacts { pane, pid: 77, frameworks }.sent_by(Origin::System));
        sneak(&mut m, Origin::User);
        let effects = m.update(Action::AxModeChecked { pid: 77, already: false }.sent_by(Origin::System));
        let write = Effect::AxModeWrite {
            pid: 77,
            attribute: Attribute::EnhancedUserInterface,
            on: true,
            settle_ms: 2300,
            animates_moves: true,
        };
        assert_eq!(effects.iter().filter(|e| **e == write).count(), 1);
        assert_eq!(m.ax_mode.ours(), [(77, Attribute::EnhancedUserInterface)]);
    }
}
