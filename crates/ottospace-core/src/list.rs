//! List mode: the secondary bar has the keyboard. Keys move a selection over its rows and act on it.

use crate::marks::MarkId;
use crate::tasks::{Heading, TaskId};

/// What a row of the secondary bar stands for.
#[derive(Clone, Debug, PartialEq)]
pub enum ListRow {
    /// A repository or worktree, by path.
    Repo(String),
    /// A repository's name over its rows, by path. Opening it folds or unfolds them.
    RepoHead(String),
    /// A group's folder over the repositories it holds, by path. Opening it folds or unfolds them.
    RepoGroup(String),
    Task(TaskId),
    /// The fold row of a routine's open runs past the cap, by the routine's name. Opening it folds or unfolds them.
    RunFold(String),
    /// A heading of the Tasks section. Opening it folds or unfolds it.
    Heading(Heading),
    /// A project of the Project view (`None`: no project), and its "Done" line. Opening one folds or unfolds it.
    Project(Option<String>),
    ProjectDone(Option<String>),
    /// A session no task has adopted, by runner and id.
    Session(String, String),
    Mark(MarkId),
    /// A meeting of the Calendar section, by its id. Opening it joins it.
    Meeting(u64),
    /// A project of the Projects section, by its path.
    ProjectEntry(String),
    /// A routine of the Routines section, by its name.
    Routine(String),
    /// A file of the Routines section that did not read, by its path in the folder.
    RoutineFile(String),
    /// A group's heading in the Routines section, by its repository (None: global): ↵ folds it.
    RoutineGroup(Option<String>),
    /// A routine's run under its row in the Routines section, by its task: ↵ opens it.
    RoutineRun(crate::tasks::TaskId),
    /// A skill of the Skills section, by its folder as listed (`Skill::at`).
    Skill(String),
    /// A scope's heading in the Skills section: ↵ folds it.
    SkillGroup(crate::skills::Scope),
    /// An agent of the Agents section, by its name; its tasks are `Task` rows after it.
    Agent(String),
    /// A changed file of the Changes section, by where it is and its path.
    Change(crate::changes::Area, String),
}

/// Where a vim motion takes list mode's selection, never wrapping: `gg` the first row, `G` the
/// last, `⌃d` `⌃u` half a page (`By`, rows the shell counts).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Jump {
    First,
    Last,
    By(i32),
}

/// What a key does in list mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListKey {
    /// Down (positive) or up.
    Move(i32),
    /// `g`: `gg`'s first half.
    G,
    Jump(Jump),
    /// `⌃d` (positive) or `⌃u`: half a page.
    Page(i32),
    /// Open the selected row. `down`: split down, not right.
    Open {
        down: bool,
    },
    /// The next (positive) or previous section.
    Section(i32),
    /// The four task moves. They do nothing on a row that is not a task.
    Snooze,
    Hold,
    Dismiss,
    Undo,
    /// Move the selected mark down (positive) or up the list.
    Reorder(i32),
    /// Type the selected mark's name, or its letter.
    Rename,
    Letter,
    /// Add the tab on show to the selected workbook.
    Add,
    /// ← or →: across zones, from a rail (`model::zones`); in the Calendar, a day back or on.
    Side(i32),
    /// `t`: the Calendar's today.
    Today,
    /// `b`: in Changes, its branch group's base menu.
    Base,
    Leave,
}

/// List-mode keys: arrows or `j`/`k` move, `gg` and `G` go to the first and last row, ↵ opens (⇧↵ splits down; space opens too, for a
/// heading that folds), Tab changes section, `s` `h` `x` `u` act on a task, Esc leaves. On a mark: `x` removes it, `r` renames
/// it, `m` gives it a letter, ⇧J ⇧K (or ⇧↓ ⇧↑) move it.
/// On a workbook: `a` adds the tab on show to it. In the Calendar: ← and → a day, `t` today. In
/// Changes: `b` its base menu.
pub fn list_key(key: &str, shift: bool) -> Option<ListKey> {
    Some(match key {
        "down" | "j" if shift => ListKey::Reorder(1),
        "up" | "k" if shift => ListKey::Reorder(-1),
        "g" if shift => ListKey::Jump(Jump::Last),
        "g" => ListKey::G,
        "down" | "j" => ListKey::Move(1),
        "up" | "k" => ListKey::Move(-1),
        "enter" => ListKey::Open { down: shift },
        "space" => ListKey::Open { down: false },
        "tab" => ListKey::Section(if shift { -1 } else { 1 }),
        "s" => ListKey::Snooze,
        "h" => ListKey::Hold,
        "x" => ListKey::Dismiss,
        "u" => ListKey::Undo,
        "r" => ListKey::Rename,
        "m" => ListKey::Letter,
        "a" => ListKey::Add,
        "t" => ListKey::Today,
        "b" => ListKey::Base,
        "escape" => ListKey::Leave,
        "left" => ListKey::Side(-1),
        "right" => ListKey::Side(1),
        _ => return None,
    })
}

/// The scroll that shows `top..bottom` in `viewport`, moved as little as it can from `scroll`: list
/// mode's selected row, the Calendar's selected block.
pub fn reveal(scroll: f32, viewport: f32, (top, bottom): (f32, f32)) -> f32 {
    if top < scroll {
        top
    } else if bottom > scroll + viewport {
        (bottom - viewport).min(top)
    } else {
        scroll
    }
}

/// A list-mode key with ⌃: `⌃d` and `⌃u` page down and up.
pub fn list_ctrl_key(key: &str) -> Option<ListKey> {
    match key {
        "d" => Some(ListKey::Page(1)),
        "u" => Some(ListKey::Page(-1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_out_of_view_scrolls_just_into_it() {
        // Above the view: up to it; below: just into it; shown: not at all.
        assert_eq!(reveal(100., 300., (40., 70.)), 40.);
        assert_eq!(reveal(100., 300., (420., 450.)), 150.);
        assert_eq!(reveal(100., 300., (200., 230.)), 100.);
        // Taller than the view: its top.
        assert_eq!(reveal(0., 100., (300., 500.)), 300.);
    }

    #[test]
    fn keys_move_open_and_act() {
        assert_eq!((list_key("j", false), list_key("up", false)), (Some(ListKey::Move(1)), Some(ListKey::Move(-1))));
        assert_eq!(list_key("enter", true), Some(ListKey::Open { down: true }));
        assert_eq!(list_key("space", false), Some(ListKey::Open { down: false }));
        assert_eq!(
            (list_key("tab", false), list_key("tab", true)),
            (Some(ListKey::Section(1)), Some(ListKey::Section(-1)))
        );
        assert_eq!(list_key("x", false), Some(ListKey::Dismiss));
        assert_eq!(
            (list_key("j", true), list_key("up", true)),
            (Some(ListKey::Reorder(1)), Some(ListKey::Reorder(-1)))
        );
        assert_eq!((list_key("r", false), list_key("m", false)), (Some(ListKey::Rename), Some(ListKey::Letter)));
        assert_eq!(list_key("q", false), None);
        assert_eq!((list_key("g", false), list_key("g", true)), (Some(ListKey::G), Some(ListKey::Jump(Jump::Last))));
        assert_eq!(
            (list_ctrl_key("d"), list_ctrl_key("u"), list_ctrl_key("x")),
            (Some(ListKey::Page(1)), Some(ListKey::Page(-1)), None)
        );
    }
}
