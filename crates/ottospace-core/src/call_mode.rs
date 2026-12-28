//! Call mode: while the user is in a call, what agents run gives way to it
//! (`docs/ai/call-mode.md`). Pure: the shell says whether a call is on, and slows the processes.

use serde::{Deserialize, Serialize};

use crate::model::{Effect, Model};

/// What a socket request to change it answers: a client's work is what it slows.
pub const USERS_ALONE: &str = "only you change call mode";
/// What a client's made-up call answers.
pub const CALL_SHELLS: &str = "only ottospace looks whether a call is on";

/// What the status bar's menu picked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Off,
    /// While another app uses a microphone.
    #[default]
    Auto,
    /// Until picked otherwise, or a restart: the settings keep Auto.
    On,
}

/// The menu's rows, in order.
pub const PICKS: [Mode; 3] = [Mode::Off, Mode::Auto, Mode::On];

impl Mode {
    /// What the settings file keeps of it: an On forgotten would slow every agent for good.
    pub fn saved(self) -> Mode {
        if self == Mode::On { Mode::Auto } else { self }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallMode {
    pub mode: Mode,
    /// A call is on, as last heard.
    pub in_call: bool,
}

impl CallMode {
    /// Whether agents' commands give way now.
    pub fn on(&self) -> bool {
        match self.mode {
            Mode::Off => false,
            Mode::Auto => self.in_call,
            Mode::On => true,
        }
    }

    /// A row's words, the one in force checked: `✓ Auto · in a call`.
    pub fn label(&self, pick: Mode) -> String {
        let check = if self.mode == pick { "✓ " } else { "" };
        let words = match pick {
            Mode::Off => "Off",
            Mode::Auto if self.in_call => "Auto · in a call",
            Mode::Auto => "Auto · no call",
            Mode::On => "On · agents' commands run slower",
        };
        format!("{check}{words}")
    }
}

impl Model {
    /// The user's pick, to the settings file; the shell's own (read from it) is not written back.
    pub(crate) fn set_call_mode(&mut self, mode: Mode, effects: &mut Vec<Effect>) {
        self.call_mode.mode = mode;
        if self.by_user {
            effects.push(Effect::SaveCallMode { mode: mode.saved() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};
    use crate::row_menu::MenuOf;

    #[test]
    fn auto_follows_the_call_and_the_other_picks_do_not() {
        let on = |mode, in_call| CallMode { mode, in_call }.on();
        assert_eq!([on(Mode::Auto, false), on(Mode::Auto, true)], [false, true]);
        assert_eq!([on(Mode::Off, true), on(Mode::On, false)], [false, true]);
    }

    #[test]
    fn a_row_says_whether_a_call_is_on() {
        let mut c = CallMode::default();
        assert_eq!(PICKS.map(|p| c.label(p)), ["Off", "✓ Auto · no call", "On · agents' commands run slower"]);
        c.in_call = true;
        assert_eq!(c.label(Mode::Auto), "✓ Auto · in a call");
    }

    #[test]
    fn the_users_pick_is_saved_and_a_client_picks_nothing() {
        let mut m = Model::default();
        let open = || Action::RowMenu { row: MenuOf::CallMode, dots: None, keys: false };
        assert_eq!(m.refusal(&open(), Origin::Socket), Some(USERS_ALONE));
        assert_eq!(m.refusal(&Action::CallMode { mode: Mode::Off }, Origin::Socket), Some(USERS_ALONE));
        assert_eq!(m.refusal(&Action::CallHeard { in_call: true }, Origin::Socket), Some(CALL_SHELLS));
        m.update(open().sent_by(Origin::User));
        let effects = m.update(Action::RowMenuChoose { index: Some(2) }.sent_by(Origin::User));
        assert!(m.call_mode.on() && m.row_menu.is_none());
        assert!(effects.contains(&Effect::SaveCallMode { mode: Mode::Auto }), "On is not kept: {effects:?}");
    }

    #[test]
    fn the_settings_pick_is_not_written_back() {
        let mut m = Model::default();
        let effects = m.update(Action::CallMode { mode: Mode::Off }.sent_by(Origin::System));
        assert!(!effects.iter().any(|e| matches!(e, Effect::SaveCallMode { .. })), "{effects:?}");
        m.update(Action::CallHeard { in_call: true }.sent_by(Origin::System));
        assert!(!m.call_mode.on());
    }
}
