//! The left sidebar's width: the open section's list beside the rail, its right edge dragged.

/// The sidebar's width in points when nobody has dragged it, and the least and most it takes.
pub const WIDTH: f32 = 260.;
pub const MIN_WIDTH: f32 = 200.;
pub const MAX_WIDTH: f32 = 600.;

/// Why a client's pin of the sidebar, or unpin, is refused: it moves every pane.
pub const PIN_USERS: &str = "only the user pins the sidebar or floats it again";
/// Why a client's or a timer's opening or closing of the pinned sidebar is refused: the panes move.
pub const DOCKED_USERS: &str = "only the user opens or closes the pinned sidebar";

/// The width asked for (a drag, `layout.json`), within bounds; not a number: the default.
pub fn width(asked: f32) -> f32 {
    crate::layout_file::bounded(asked, MIN_WIDTH, MAX_WIDTH, WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout_file::{parse, write};
    use crate::model::{Action, Model, Origin};

    #[test]
    fn a_drag_of_its_edge_sets_its_width_within_bounds() {
        let mut m = Model::default();
        assert_eq!(m.sidebar_width, WIDTH);
        for (asked, set) in [(320., 320.), (9e9, MAX_WIDTH), (0., MIN_WIDTH), (f32::NAN, WIDTH)] {
            m.update(Action::SidebarResize { width: asked });
            assert_eq!(m.sidebar_width, set, "asked {asked}");
        }
    }

    /// `layout.json` keeps it for the next run; an older file, with none, has the default.
    #[test]
    fn its_width_comes_back_and_an_older_file_has_the_default() {
        let mut m = Model::default();
        m.update(Action::SidebarResize { width: 333. });
        let written = write(&m.layout_file(&[], &[], 0));
        let restore = |text: &str| {
            let mut fresh = Model::default();
            let layout = Box::new(parse(text).unwrap());
            let action = Action::RestoreLayout { layout, gone: Vec::new(), home: None, launch: false };
            fresh.update(action.sent_by(Origin::System));
            fresh.sidebar_width
        };
        assert_eq!(restore(&written), 333.);
        let older = written.replace("\"sidebar_width\": 333.0,", "");
        assert!(!older.contains("sidebar_width"), "{older}");
        assert_eq!(restore(&older), WIDTH);
    }
}
