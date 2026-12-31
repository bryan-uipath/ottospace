//! List mode: the secondary bar has the keyboard. Keys move a selection over its rows and act on it.

use crate::marks::MarkId;
use crate::tasks::{Heading, TaskId};

/// A group of a section's rows, under a heading that folds it (`Action::GroupFold`). A repository is by
/// path; none: Global.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListGroup {
    Apps(Option<String>),
    Factories(Option<String>),
    /// The agents Taloplex has, or the user's own.
    BuiltIn,
    Saved,
    /// The changed files of an area (Changes).
    Changes(crate::changes::Area),
    /// A heading of a section `config.ts` gave, by the section's number and its key.
    Own(u16, String),
}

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
    /// A project, area or resource of the Projects section, or a folder in one, by its path.
    ProjectEntry(String),
    /// A file under an unfolded one, or an idea, by its path: ↵ opens it. A project's tasks are `Task` rows
    /// after its files.
    ProjectFile(String),
    /// A link of a project's note, by the project's path and its place among them: ↵ opens it.
    ProjectLink(String, usize),
    /// A heading of the Projects section: ↵ folds it.
    ProjectGroup(crate::projects::Group),
    /// An item of the to-do list, by its line in the note: ↵ ticks it.
    Todo(usize),
    /// A heading of the to-do note over its items: ↵ folds it.
    TodoHead(String),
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
    /// An app of the Apps section, by its id: ↵ opens it.
    Applet(String),
    /// A factory of the Factories section, by its file: ↵ opens it.
    Factory(String),
    /// An agent of the Agents section, by its name; its tasks are `Task` rows after it.
    Agent(String),
    /// A changed file of the Changes section, by where it is and its path.
    Change(crate::changes::Area, String),
    /// A session of the History section, by runner and id.
    Past(String, String),
    /// A row of a section `config.ts` gave, by its key: ↵ opens its file.
    Own(String),
    /// A group's heading in Agents, Apps or Factories: ↵ folds it.
    Group(ListGroup),
    /// A row of a section with nothing in it, by its place: ↵ adds, as a click does (the shell's `empty_act`).
    Empty(usize),
}

/// What a key does in list mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListKey {
    /// Down (positive) or up.
    Move(i32),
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

/// List-mode keys: arrows or `j`/`k` move, ↵ opens (⇧↵ splits down; space opens too, for a
/// heading that folds), Tab changes section, `s` `h` `x` `u` act on a task, Esc leaves. On a mark: `x` removes it, `r` renames
/// it, `m` gives it a letter, ⇧J ⇧K (or ⇧↓ ⇧↑) move it.
/// On a workbook: `a` adds the tab on show to it. In the Calendar: ← and → a day, `t` today. In
/// Changes: `b` its base menu.
pub fn list_key(key: &str, shift: bool) -> Option<ListKey> {
    Some(match key {
        "down" | "j" if shift => ListKey::Reorder(1),
        "up" | "k" if shift => ListKey::Reorder(-1),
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
    }
}
