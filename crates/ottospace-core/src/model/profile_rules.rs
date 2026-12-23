//! Agent Permissions… (`profile_rules::Dialog`): opened on a web pane's profile, changed by the
//! user's clicks and keys, and on Save written to `web_profiles`.

use super::{Action, Effect, Model};
use crate::profile_rules::{Dialog, Row, UNREAD};

/// `at` moved one step the way of `delta` within three, stopping at the ends.
fn step(at: usize, delta: i32) -> usize {
    at.saturating_add_signed(delta.signum() as isize).min(2)
}

impl Model {
    pub(crate) fn profile_rules_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        if let Action::ProfileRulesOpen { pane } = action {
            let Some(profile) = self.profile_of(pane) else { return };
            if self.agent.profiles_unread {
                return effects.push(Effect::Notice { text: UNREAD.into() });
            }
            let rule = self.profile_rule(&profile);
            self.profile_rules = Some(Dialog { profile, rule, row: Row::Agents });
            return;
        }
        let Some(dialog) = self.profile_rules.as_mut() else { return };
        match action {
            Action::ProfileRulesMove { delta } => {
                let at = Row::ALL.iter().position(|row| *row == dialog.row).unwrap_or_default();
                dialog.row = Row::ALL[step(at, delta)];
            }
            Action::ProfileRulesStep { delta } => dialog.pick(dialog.row, step(dialog.picked(dialog.row), delta)),
            Action::ProfileRulesPick { row, option } => dialog.pick(row, option),
            Action::ProfileRulesSave => {
                let Some(Dialog { profile, rule, .. }) = self.profile_rules.take() else { return };
                // Unchanged: the file is left as it is.
                if rule != self.profile_rule(&profile) {
                    effects.push(Effect::SaveProfileRule { profile, rule });
                }
            }
            Action::ProfileRulesClose => self.profile_rules = None,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Kind, Origin, PaneId};
    use super::*;
    use crate::agent_mode::{Devtools, Level, WebReach};
    use crate::settings::with_profile_rule;

    fn read(m: &mut Model, text: &str) {
        m.update(Action::SettingsRead { text: text.into(), written: false }.sent_by(Origin::System));
    }

    /// A model with a web page open, and its pane.
    fn page() -> (Model, PaneId) {
        let mut m = Model::default();
        m.update(Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false });
        let pane = m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).expect("a page");
        (m, pane)
    }

    #[test]
    fn the_users_save_writes_the_profiles_rule_and_agents_get_it() {
        let (mut m, pane) = page();
        assert!(m.develops(pane, "https://example.com/a").is_err(), "default: DevTools on this Mac alone");
        m.update(Action::ProfileRulesOpen { pane });
        assert!(!m.keys_to_pane(), "the page gets no key meanwhile");
        // ↓ to DevTools, → to Any site.
        m.update(Action::ProfileRulesMove { delta: 1 });
        m.update(Action::ProfileRulesStep { delta: 1 });
        m.update(Action::ProfileRulesStep { delta: 1 });
        let effects = m.update(Action::ProfileRulesSave);
        let rule = (Level::Act, Devtools::On, WebReach::Local);
        assert_eq!(effects, [Effect::SaveProfileRule { profile: "default".into(), rule }]);
        assert!(m.profile_rules.is_none());
        read(&mut m, &with_profile_rule("", "default", rule).expect("written"));
        assert_eq!(m.develops(pane, "https://example.com/a"), Ok(()));
    }

    #[test]
    fn a_client_changes_no_rule_and_esc_or_no_change_writes_none() {
        let (mut m, pane) = page();
        let open = Action::ProfileRulesOpen { pane };
        assert_eq!(m.refusal(&open, Origin::Socket), Some(crate::profile_rules::USERS_ALONE));
        m.update(open.clone());
        assert_eq!(m.update(Action::ProfileRulesSave), []);
        m.update(open.clone());
        m.update(Action::ProfileRulesPick { row: Row::Agents, option: 0 });
        assert_eq!(m.update(Action::ProfileRulesClose), []);
        assert!(m.profile_rules.is_none());
        // Rules that cannot be read are the user's to fix: the dialog would hide them.
        let mut m = Model::default();
        read(&mut m, r#"{"web_profiles": {"default": {"agents": "nope"}}}"#);
        m.update(Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false });
        let pane = m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).expect("a page");
        assert_eq!(m.update(Action::ProfileRulesOpen { pane }), [Effect::Notice { text: UNREAD.into() }]);
    }

    #[test]
    fn a_save_keeps_the_rest_of_the_file() {
        let rule = (Level::See, Devtools::Off, WebReach::Public);
        let text = r#"{
  "opacity": 0.9,
  "web_profiles": {"Work": {"about": "tenants", "agents": "act"}, "work ": {}, "home": {"agents": "off"}}
}"#;
        let new = with_profile_rule(text, "work", rule).expect("written");
        let value: serde_json::Value = serde_json::from_str(&new).expect("JSON");
        assert_eq!(
            value,
            serde_json::json!({"opacity": 0.9, "web_profiles": {
                "Work": {"about": "tenants", "agents": "see", "devtools": "off", "reach": "public"},
                "home": {"agents": "off"}}})
        );
        assert!(new.starts_with("{\n  \"opacity\": 0.9,\n"), "its spacing: {new}");
        for wrong in [r#"{"web_profiles": []}"#, r#"{"web_profiles": {"home": {"agents": "x"}}}"#, "{"] {
            assert!(with_profile_rule(wrong, "work", rule).is_err(), "{wrong}");
        }
    }
}
