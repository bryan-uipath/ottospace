//! Quick Look: a chat's picture shown big over the window, the user's click on its thumbnail.
//! ← → step through that message's pictures, Esc closes, Open in Pane puts it in a viewer beside.
//! It moves no pane: it covers them until closed. Only the user opens one.

use super::{Action, Effect, Model};
use crate::Axis;
use serde::ser::SerializeStruct;

/// Why a client's `QuickLookOpen` does nothing: a picture over the window is the user's ask alone.
pub const USERS_ALONE: &str = "only the user opens a picture over the window";
/// Why an action waits while one shows.
pub const OPEN: &str = "a picture is open over the window";

/// The pictures of one message, and the one on show.
#[derive(Clone, Debug, PartialEq)]
pub struct QuickLook {
    /// Their paths, checked by the shell (in the task's checkout). Never in the state.
    pub pictures: Vec<String>,
    pub at: usize,
    /// Open in Pane is offered: not for a message's images, private files whose names a pane
    /// would put in the state, and which go once no message shows them.
    pub pane: bool,
}

/// In the state: where it is among how many, never a path.
impl serde::Serialize for QuickLook {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut out = s.serialize_struct("QuickLook", 2)?;
        out.serialize_field("at", &self.at)?;
        out.serialize_field("of", &self.pictures.len())?;
        out.end()
    }
}

impl QuickLook {
    /// The picture on show.
    pub fn shown(&self) -> Option<&str> {
        self.pictures.get(self.at).map(String::as_str)
    }
}

impl Model {
    /// What lies over the workspace gives way: the key reference, the picker, the palette, a picture.
    pub(super) fn clear_overlays(&mut self) {
        (self.keys, self.picker, self.palette, self.quick_look) = (false, None, None, None);
        self.keys_over_talk = None;
    }

    pub(super) fn quick_look(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            // One that names no picture opens none.
            Action::QuickLookOpen { pictures, at, pane } if at < pictures.len() => {
                // One overlay at a time; a live app's window would cover it.
                self.clear_overlays();
                self.quick_look = Some(QuickLook { pictures, at, pane });
                self.leave(effects);
            }
            // It stops at either end: a step past the last is no surprise jump to the first.
            Action::QuickLookStep { delta } => {
                if let Some(look) = &mut self.quick_look {
                    let last = look.pictures.len().saturating_sub(1) as i64;
                    look.at = (look.at as i64 + i64::from(delta)).clamp(0, last) as usize;
                }
            }
            Action::QuickLookClose => self.quick_look = None,
            // In a viewer pane beside the focused one; the overlay goes.
            Action::QuickLookPane if self.quick_look.as_ref().is_some_and(|look| !look.pane) => {}
            Action::QuickLookPane => {
                if let Some(path) = self.quick_look.take().and_then(|look| look.shown().map(str::to_owned)) {
                    self.open_file(path, Axis::Right, None, false, None, false, effects);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{OPEN, USERS_ALONE};
    use crate::Axis::Right;
    use crate::model::{Action, Kind, Model, Origin};

    fn look(m: &mut Model, n: usize, at: usize) {
        let pictures = (0..n).map(|i| format!("/repo/shot-{i}.png")).collect();
        m.update(Action::QuickLookOpen { pictures, at, pane: true });
    }

    #[test]
    fn a_picture_opens_steps_within_its_message_and_closes() {
        let mut m = Model::default();
        look(&mut m, 3, 1);
        assert_eq!(m.quick_look.as_ref().and_then(|l| l.shown()), Some("/repo/shot-1.png"));
        m.update(Action::QuickLookStep { delta: 1 });
        m.update(Action::QuickLookStep { delta: 1 });
        assert_eq!(m.quick_look.as_ref().map(|l| l.at), Some(2), "stops at the last");
        m.update(Action::QuickLookStep { delta: -5 });
        assert_eq!(m.quick_look.as_ref().map(|l| l.at), Some(0), "and at the first");
        m.update(Action::QuickLookClose);
        assert!(m.quick_look.is_none());
        // One that names no picture opens none.
        look(&mut m, 2, 2);
        assert!(m.quick_look.is_none());
        // A message's image: no pane, ↵ leaves it on show.
        let private = vec!["/home/images/00000000000000ab.png".to_string()];
        m.update(Action::QuickLookOpen { pictures: private, at: 0, pane: false });
        assert!(m.update(Action::QuickLookPane).is_empty());
        assert!(m.quick_look.is_some());
    }

    #[test]
    fn open_in_pane_puts_the_picture_in_a_viewer_and_the_overlay_goes() {
        let mut m = Model::default();
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        let panes = m.panes.len();
        look(&mut m, 2, 1);
        m.update(Action::QuickLookPane);
        assert!(m.quick_look.is_none());
        assert_eq!(m.panes.len(), panes + 1);
        let viewer = m.panes.iter().find_map(|pane| match &pane.kind {
            Kind::File { path } => Some(path.clone()),
            _ => None,
        });
        assert_eq!(viewer.as_deref(), Some("/repo/shot-1.png"));
    }

    #[test]
    fn only_the_user_opens_one_and_the_panes_wait_behind_it() {
        let mut m = Model::default();
        let open = Action::QuickLookOpen { pictures: vec!["/repo/a.png".into()], at: 0, pane: true };
        for origin in [Origin::Socket, Origin::System] {
            assert_eq!(m.refusal(&open, origin), Some(USERS_ALONE));
            m.update(open.clone().sent_by(origin));
            assert!(m.quick_look.is_none());
        }
        m.update(open);
        let split = Action::Split { axis: Right, kind: Kind::Terminal };
        assert_eq!(m.waits(&split), Some(OPEN));
        m.update(Action::QuickLookClose);
        assert_eq!(m.waits(&split), None);
    }

    #[test]
    fn nothing_opens_hidden_under_it_and_a_shell_that_exited_still_closes() {
        let mut m = Model::default();
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        look(&mut m, 1, 0);
        // The palette and sneak mode would sit under the picture, with no key reaching them.
        assert!(m.waits(&Action::PaletteOpen).is_some());
        m.update(Action::SneakEnter { targets: Vec::new() });
        assert!(m.sneak.is_none());
        // A shell's exit is no step of the user's: its pane goes.
        let panes = m.panes.len();
        let shell = m.panes.last().map(|pane| pane.id);
        m.update(Action::Close { pane: shell }.sent_by(Origin::System));
        assert_eq!(m.panes.len(), panes - 1);
        // The key reference takes its place.
        m.update(Action::ToggleKeys);
        assert!(m.keys && m.quick_look.is_none());
    }

    #[test]
    fn the_state_says_where_it_is_never_a_path() {
        let mut m = Model::default();
        look(&mut m, 3, 1);
        let state = serde_json::to_value(&m.quick_look).unwrap();
        assert_eq!(state, serde_json::json!({"at": 1, "of": 3}));
    }
}
