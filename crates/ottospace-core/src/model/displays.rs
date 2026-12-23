//! Displays, as the shell read them.

use serde::{Deserialize, Serialize};

use super::Model;
use crate::ax::Frame;

/// Why anyone but the shell's watcher may not say what the displays are.
pub const SHELLS_ALONE: &str = "only ottospace reads the displays";

/// A display, as the shell read it. `uid` is its UUID: the same monitor keeps it across
/// unplugs and restarts. Never in the state: it names the user's hardware.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub uid: String,
    /// Global, top-left origin, in points (the AX space).
    pub frame: Frame,
    pub scale: f32,
    /// Below the menu bar, beside the Dock, as AppKit says; none when it was not asked.
    #[serde(default)]
    pub visible: Option<Frame>,
}

impl Display {
    /// Where windows go: its visible area, else all of it.
    pub fn usable(&self) -> Frame {
        self.visible.unwrap_or(self.frame)
    }
}

impl Model {
    /// The displays, left to right, then top to bottom.
    pub fn displays(&self) -> &[Display] {
        &self.displays
    }

    /// The place in `displays` of the main window's display.
    pub fn main_display(&self) -> Option<usize> {
        self.displays.iter().position(|d| Some(&d.uid) == self.main_display.as_ref())
    }

    /// The displays the shell read, and the main window's.
    pub(crate) fn set_displays(&mut self, mut displays: Vec<Display>, main: Option<String>) {
        displays
            .sort_by(|a, b| (a.frame.x, a.frame.y).partial_cmp(&(b.frame.x, b.frame.y)).unwrap_or(a.uid.cmp(&b.uid)));
        let was = std::mem::replace(&mut self.main_display, main);
        self.displays = displays;
        self.side_rail_follow(was.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};

    fn display(uid: &str, x: f64) -> Display {
        Display { uid: uid.into(), frame: Frame::new(x, 0., 1728., 1117.), scale: 2., visible: None }
    }

    #[test]
    fn displays_are_in_screen_order_and_only_the_shell_says_them() {
        let mut m = Model::default();
        let displays = vec![display("c", 3456.), display("a", -1728.), display("b", 0.)];
        m.update(Action::SetDisplays { displays, main: Some("b".into()) }.sent_by(Origin::System));
        let uids: Vec<&str> = m.displays().iter().map(|d| d.uid.as_str()).collect();
        assert_eq!((uids, m.main_display()), (vec!["a", "b", "c"], Some(1)));
        m.update(Action::SetDisplays { displays: vec![], main: None }.sent_by(Origin::Socket));
        assert_eq!(m.displays().len(), 3);
    }
}
