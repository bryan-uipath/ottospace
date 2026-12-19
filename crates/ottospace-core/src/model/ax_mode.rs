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
    /// its app's reason, while the mode lasts and the pane is there; a client's is none. So is each
    /// app the user's comment mode went over, while it lasts. A new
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
        // The user's comment mode: each app it went over (comment actions are the user's alone).
        let commented = self.comment.as_ref().map(|comment| &comment.apps).into_iter().flatten();
        for (&pid, (name, bundle, family)) in commented.filter(|_| self.features.on(Feature::AxMode)) {
            if let Some(mode) = ax_mode::profile(bundle.as_deref(), *family) {
                wanted.entry(pid).or_insert_with(|| (name.clone(), mode, Vec::new())).2.push(Reason::Comment);
            }
        }
        let mut apps = Vec::new();
        for mut app in std::mem::take(&mut self.ax_mode.apps) {
            match wanted.remove(&app.pid) {
                Some((_, _, reasons)) => {
                    app.reasons = reasons;
                    apps.push(app);
                }
                // No reason left: off, if ottospace turned it on. A check on its way is dropped.
                None if app.ours() => {
                    self.ax_mode.wrote_off.insert(app.pid);
                    effects.push(write(&app, false));
                }
                None => {}
            }
        }
        for (pid, (app, mode, reasons)) in wanted {
            let Mode { attribute, full_nodes, .. } = mode;
            self.ax_mode.checks += 1;
            let (check, count) = (self.ax_mode.checks, !self.ax_mode.wrote_off.contains(&pid));
            effects.push(Effect::AxModeCheck { pid, check, attribute, full_nodes, count });
            apps.push(App { pid, app, by: By::Checking, filled: false, reasons, mode, check, settling: false });
        }
        self.ax_mode.apps = apps;
        // The window under comment mode's pointer is of an app building its tree: the panel says so.
        if let Some(comment) = &mut self.comment {
            let pid = comment.under.as_ref().filter(|under| !under.ignored).map(|under| under.pid);
            // Only once ottospace's write is made: a check may find it on already.
            let app = pid.and_then(|pid| self.ax_mode.app(pid));
            comment.building = app.is_some_and(|app| app.settling);
            let refining = app.is_some_and(|app| app.settling || app.by == By::Checking);
            if refining != comment.refining {
                comment.refining = refining;
                comment.repick();
            }
        }
    }

    pub(super) fn ax_mode_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        // The shell's own news, never the user's hand (as `AppUsed`); a client's is refused.
        let news =
            matches!(action, Action::AxFacts { .. } | Action::AxModeChecked { .. } | Action::AxModeFilled { .. });
        if news && self.by_user {
            return;
        }
        match action {
            Action::AxFacts { pane, pid, frameworks } => {
                if matches!(self.pane(pane).map(|pane| &pane.kind), Some(Kind::App { .. })) && pid > 0 {
                    let family = ax_mode::family(&frameworks);
                    self.ax_mode.facts.insert(pane, Facts { pid, family });
                }
            }
            Action::AxModeChecked { pid, check, already } => {
                let Some(app) = self.ax_mode.apps.iter_mut().find(|app| app.pid == pid) else { return };
                if app.by != By::Checking || app.check != check {
                    return;
                }
                // Already on, or not known: never ottospace's to write, on or off.
                if already {
                    app.by = By::Already;
                } else {
                    (app.by, app.settling) = (By::Ottospace, true);
                    effects.push(write(app, true));
                }
            }
            Action::AxModeFilled { pid, filled } => {
                if let Some(app) = self.ax_mode.apps.iter_mut().find(|app| app.pid == pid && app.ours()) {
                    (app.filled, app.settling) = (filled, false);
                    // Read again even if not seen to fill: the count is of its main window, and a
                    // slow tree may fill after the watch.
                    if app.reasons.contains(&Reason::Comment) {
                        self.comment_filled(pid, effects);
                    }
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
        vec![ax_mode::ELECTRON_FRAMEWORK.into()]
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

    /// The shell's answer to the check `pid`'s entry asked.
    fn checked(m: &mut Model, pid: i32, already: bool) -> Vec<Effect> {
        let check = m.ax_mode.app(pid).map_or(0, |app| app.check);
        m.update(Action::AxModeChecked { pid, check, already }.sent_by(Origin::System))
    }

    fn sneak(m: &mut Model, origin: Origin) -> Vec<Effect> {
        let frame = crate::ax::Frame { x: 0., y: 0., w: 20., h: 20. };
        let target =
            crate::ax::Target { frame, source: crate::ax::Source::Own { id: "c0".into() }, clip: None, key: None };
        m.update(Action::Sneak { targets: vec![target] }.sent_by(origin))
    }

    #[test]
    fn the_users_sneak_turns_the_mode_on_and_its_end_turns_it_off() {
        let (mut m, pane) = slack();
        let effects = sneak(&mut m, Origin::User);
        let check = Effect::AxModeCheck {
            pid: SLACK,
            check: 1,
            attribute: Attribute::ManualAccessibility,
            full_nodes: 60,
            count: true,
        };
        assert!(effects.contains(&check), "{effects:?}");
        assert_eq!(m.ax_mode.of_pane(pane).map(|app| app.by), Some(By::Checking));
        let effects = checked(&mut m, SLACK, false);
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
        let effects = checked(&mut m, SLACK, true);
        assert_eq!((writes(&effects), m.ax_mode.of_pane(pane).map(|app| app.by)), (vec![], Some(By::Already)));
        // The icon's click does nothing to it.
        m.update(Action::AxModeOff { pane });
        assert_eq!(writes(&m.update(Action::LeaveSneak)), []);
        // A late answer for an app with no reason left writes nothing either.
        assert_eq!(
            writes(&m.update(Action::AxModeChecked { pid: SLACK, check: 1, already: false }.sent_by(Origin::System))),
            []
        );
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
            Action::AxModeChecked { pid: SLACK, check: 1, already: false },
            Action::AxModeFilled { pid: SLACK, filled: true },
        ] {
            assert_eq!(m.refusal(&action, Origin::Socket), Some(ax_mode::SHELLS_ALONE));
            assert_eq!(m.refusal(&action, Origin::User), None, "the shell's own news comes as System");
        }
        assert_eq!(m.refusal(&Action::AxModeOff { pane }, Origin::Socket), Some(ax_mode::USERS_ALONE));
        assert_eq!(m.refusal(&Action::AxModeOff { pane }, Origin::System), Some(ax_mode::USERS_ALONE));
        // Nor does one the user's hand sends count: it is the shell's news, ignored.
        for origin in [Origin::Socket, Origin::User] {
            m.update(Action::AxFacts { pane, pid: 9, frameworks: electron() }.sent_by(origin));
        }
        assert_eq!(m.ax_mode.facts.get(&pane).map(|facts| facts.pid), Some(SLACK));
    }

    #[test]
    fn the_icons_click_turns_it_off_until_the_next_sneak_entry() {
        let (mut m, pane) = slack();
        sneak(&mut m, Origin::User);
        checked(&mut m, SLACK, false);
        let effects = m.update(Action::AxModeOff { pane });
        assert_eq!((writes(&effects), m.ax_mode.apps.len()), (vec![(SLACK, false)], 0));
        assert!(m.sneak.is_some(), "the icon ends the app's mode, not sneak's");
        // The user's next sneak entry asks again.
        m.update(Action::LeaveSneak);
        let effects = sneak(&mut m, Origin::User);
        assert!(effects.iter().any(|e| matches!(e, Effect::AxModeCheck { pid: SLACK, .. })));
    }

    #[test]
    fn its_panes_going_or_the_flag_off_turns_it_off() {
        let (mut m, pane) = slack();
        sneak(&mut m, Origin::User);
        checked(&mut m, SLACK, false);
        let effects = m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::Socket));
        assert_eq!((writes(&effects), m.ax_mode.facts.len()), (vec![(SLACK, false)], 0));
        let (mut m, _) = slack();
        sneak(&mut m, Origin::User);
        checked(&mut m, SLACK, false);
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
    fn an_old_checks_answer_is_dropped_and_a_tree_ottospace_wrote_off_is_not_counted() {
        let (mut m, _) = slack();
        sneak(&mut m, Origin::User);
        let first = m.ax_mode.app(SLACK).map_or(0, |app| app.check);
        checked(&mut m, SLACK, false);
        m.update(Action::LeaveSneak);
        // Again: the first check's late answer says nothing of the second session.
        let effects = sneak(&mut m, Origin::User);
        let asked = effects.iter().find_map(|e| match e {
            Effect::AxModeCheck { check, count, .. } => Some((*check, *count)),
            _ => None,
        });
        assert_eq!(asked, Some((first + 1, false)), "written off this run: the attribute alone says");
        let late = Action::AxModeChecked { pid: SLACK, check: first, already: false };
        assert_eq!(writes(&m.update(late.sent_by(Origin::System))), []);
        assert_eq!(m.ax_mode.app(SLACK).map(|app| app.by), Some(By::Checking));
    }

    /// Comment mode over a Slack window that is not in a pane: its mode goes on, the window is
    /// read again once the tree fills, and off when the mode ends.
    #[test]
    fn comment_mode_over_an_electron_window_turns_its_mode_on_and_reads_it_again() {
        use crate::capture::Source;
        use crate::model::comment::ScreenWindow;
        let mut m = Model::default();
        m.update(Action::CommentStart { draft: "d1".into(), word: "k3f9a2c41b7d".into(), images: true, chat: false });
        let source = Source::App {
            name: "Slack".into(),
            bundle: Some("com.tinyspeck.slackmacgap".into()),
            title: String::new(),
        };
        let frame = crate::ax::Frame::new(0., 0., 800., 600.);
        let family = ax_mode::Family::Electron;
        let window = ScreenWindow { id: 7, pid: SLACK, frame, source, ignored: false, family, live: false };
        let effects = m.update(Action::CommentPoint { at: [10., 10.], window: Some(window.clone()) });
        assert!(effects.contains(&Effect::CommentRead { window: 7, pid: SLACK, read: 1 }), "{effects:?}");
        assert!(effects.iter().any(|e| matches!(e, Effect::AxModeCheck { pid: SLACK, .. })), "{effects:?}");
        assert_eq!(m.ax_mode.app(SLACK).map(|app| app.reasons.clone()), Some(vec![Reason::Comment]));
        // Which apps the pointer went over is not in the state.
        assert_eq!(serde_json::to_value(&m.ax_mode).unwrap_or_default()["apps"], serde_json::json!([]));
        assert!(m.comment.as_ref().is_some_and(|c| !c.building && c.refining), "checking: nothing builds yet");
        assert_eq!(writes(&checked(&mut m, SLACK, false)), [(SLACK, true)]);
        assert!(m.comment.as_ref().is_some_and(|c| c.building && c.refining), "written: it builds");
        // The first tree came back thin: nothing outlined from it, nor taken; the filled one is asked for.
        let read = m.comment.as_ref().map_or(0, |c| c.read);
        let group = crate::ax::Node {
            role: "AXGroup".into(),
            frame: Some(crate::ax::Frame::new(0., 0., 400., 300.)),
            ..Default::default()
        };
        let root = crate::ax::Node {
            role: "AXWindow".into(),
            frame: Some(frame),
            children: vec![group],
            ..Default::default()
        };
        m.update(Action::CommentTree { window: 7, read, root, truncated: false }.sent_by(Origin::System));
        assert!(m.comment.as_ref().is_some_and(|c| c.tree.is_some() && c.outline.is_none()), "refining: no outline");
        assert!(m.update(Action::CommentTake).is_empty() && m.comment.is_some(), "nothing to take");
        // Read again even if the watch did not see it fill (a slow tree, another window).
        let effects = m.update(Action::AxModeFilled { pid: SLACK, filled: false }.sent_by(Origin::System));
        assert_eq!(effects, [Effect::CommentRead { window: 7, pid: SLACK, read: 2 }]);
        assert!(m.comment.as_ref().is_some_and(|c| c.reading && c.tree.is_none() && !c.building && !c.refining));
        // Over another app, the mode stays on: the pointer may come back.
        let elsewhere = ScreenWindow { id: 8, pid: 9, family: ax_mode::Family::AppKit, ..window };
        assert_eq!(writes(&m.update(Action::CommentPoint { at: [10., 10.], window: Some(elsewhere) })), []);
        // The mode ends: off.
        assert_eq!(writes(&m.update(Action::CommentEnd)), [(SLACK, false)]);
        assert!(m.ax_mode.apps.is_empty());
    }

    /// An app whose mode is on already is never said to be building, nor read again.
    #[test]
    fn comment_mode_over_an_app_already_on_says_nothing_builds() {
        use crate::capture::Source;
        use crate::model::comment::ScreenWindow;
        let mut m = Model::default();
        m.update(Action::CommentStart { draft: "d1".into(), word: "k3f9a2c41b7d".into(), images: true, chat: false });
        let source = Source::App { name: "Slack".into(), bundle: None, title: String::new() };
        let frame = crate::ax::Frame::new(0., 0., 800., 600.);
        let family = ax_mode::Family::Electron;
        let window = ScreenWindow { id: 7, pid: SLACK, frame, source, ignored: false, family, live: false };
        m.update(Action::CommentPoint { at: [10., 10.], window: Some(window) });
        let effects = checked(&mut m, SLACK, true);
        assert_eq!(writes(&effects), []);
        assert!(!effects.iter().any(|e| matches!(e, Effect::CommentRead { .. })), "{effects:?}");
        assert!(m.comment.as_ref().is_some_and(|c| !c.building && !c.refining));
    }

    #[test]
    fn a_chromium_write_says_its_moves_animate() {
        let mut m = Model::default();
        m.update(Action::Open { kind: app(3, "Google Chrome", "com.google.Chrome"), axis: Right, beside: None });
        let pane = m.focused.unwrap_or_default();
        let frameworks = vec!["Google Chrome Framework.framework".to_string()];
        m.update(Action::AxFacts { pane, pid: 77, frameworks }.sent_by(Origin::System));
        sneak(&mut m, Origin::User);
        let effects = checked(&mut m, 77, false);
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
