//! A task's own name: typed in its row (Rename on its menu), it wins over its title and the
//! summarizer's name (`task_names`), with the setting off too; cleared, the title shows again.

use super::Model;
use crate::edit::{Edit, Field};
use crate::inline_input::{self, InlineInput, MAX_NAME};
use crate::tasks::TaskId;

impl Model {
    /// Task rows' hover cards and buttons, off while a row menu or a task's name field is open:
    /// a card drawn below the pointer would cover them.
    pub fn task_hover(&self) -> bool {
        self.row_menu.is_none() && !matches!(self.inline_input, Some(InlineInput::Task { .. }))
    }

    /// Starts typing task `id`'s name in its row, as drawn, all selected.
    pub(crate) fn task_rename_edit(&mut self, id: TaskId) {
        let named = self.briefing.names;
        let Some(shown) = self.tasks.get(id).map(|task| task.shown_name(named).to_string()) else { return };
        if !self.inline_may_start() {
            return;
        }
        let mut text = Field::new(&shown, MAX_NAME);
        text.apply(Edit::SelectAll);
        self.inline_input = Some(InlineInput::Task { task: id, text });
    }

    /// A name typed for a task whose row went meanwhile (gone, dismissed, folded away, the bar
    /// closed): the typing ends, never typed into a field nobody sees.
    pub(crate) fn settle_task_name(&mut self) {
        if let Some(InlineInput::Task { task, .. }) = &self.inline_input
            && !self.task_listed(*task)
        {
            self.inline_input = None;
        }
    }

    /// Keeps a typed name for task `id`, cleaned (`inline_input::clean`). Empty, or its title: the title,
    /// the user's choice, never named by the summarizer. The name drawn, unchanged: nothing. Both
    /// compared as the field holds them: one line, at most `MAX_NAME` characters.
    pub(crate) fn task_rename(&mut self, id: TaskId, name: &str) {
        let named = self.briefing.names;
        let name = inline_input::clean(name);
        let Some(task) = self.tasks.get_mut(id) else { return };
        let title = inline_input::clean(&task.title);
        if name == inline_input::clean(task.shown_name(named)) && name != title {
            return;
        }
        if name.is_empty() || name == title {
            // Its title as drawn already, unpinned: ↵ unchanged pins nothing.
            if task.name.is_none() && !task.renamed {
                return;
            }
            (task.name, task.renamed) = (None, true);
            return;
        }
        (task.name, task.renamed) = (Some(name), true);
    }
}

#[cfg(test)]
mod tests {
    use crate::edit::Edit;
    use crate::model::{Action, Mode, Model, Origin};
    use crate::tasks::{Assign, State};

    const LONG: &str = "hi, i'd like to distill my agent presence prs here";

    fn model(title: &str) -> Model {
        let mut m = Model::default();
        m.update(Action::ToggleSection { section: crate::model::Section::Tasks });
        m.update(Action::TaskAdd {
            title: title.into(),
            priority: 3,
            state: State::NeedsYou,
            tab: None,
            assign: Assign::default(),
        });
        m
    }

    fn rename(m: &mut Model, text: &str) {
        m.update(Action::TaskRename { id: 1 });
        m.update(Action::FieldEdit { edit: Edit::SelectAll });
        m.update(Action::FieldEdit { edit: Edit::Insert(text.into()) });
        m.update(Action::InlineSubmit);
    }

    fn shown(m: &Model, named: bool) -> String {
        m.tasks.get(1).map(|task| task.shown_name(named).to_string()).unwrap_or_default()
    }

    #[test]
    fn a_typed_name_wins_and_an_empty_one_gives_the_title_back() {
        let mut m = model(LONG);
        m.update(Action::TaskRename { id: 1 });
        assert_eq!(
            (m.mode(), m.field().map(|(of, f)| (of, f.text().to_string()))),
            (Mode::Inline, Some(("task", LONG.chars().take(crate::inline_input::MAX_NAME).collect())))
        );
        m.update(Action::InlineCancel);
        rename(&mut m, "  Agent presence PRs\n ");
        assert_eq!((shown(&m, false), m.mode()), ("Agent presence PRs".into(), Mode::List));
        // Its hover card: the name over the prompt.
        let card = m.card(1, 0).unwrap();
        assert_eq!((card.name.as_deref(), card.title.as_str()), (Some("Agent presence PRs"), LONG));
        // Empty: the title again, and the summarizer never names it, a late answer neither.
        rename(&mut m, "  ");
        assert_eq!(shown(&m, true), LONG);
        assert!(m.names_wanted().next().is_none());
        m.update(Action::TaskNamed { id: 1, answer: Ok("Theirs".into()) }.sent_by(Origin::System));
        assert_eq!(shown(&m, true), LONG);
    }

    /// Review: ↵ on a long title or one of two lines, unchanged, pinned the field's cut copy.
    #[test]
    fn return_on_a_long_or_two_line_title_unchanged_names_nothing() {
        for title in [LONG, "fix\nthe login"] {
            let mut m = model(title);
            m.update(Action::TaskRename { id: 1 });
            m.update(Action::InlineSubmit);
            let task = m.tasks.get(1).unwrap();
            assert_eq!((task.name.as_deref(), task.renamed), (None, false), "{title:?}");
            // Its whole title typed back: the title, not a cut name.
            rename(&mut m, "x");
            rename(&mut m, title);
            assert_eq!(shown(&m, false), title);
        }
    }

    /// An agent's rename (`task_rename`, e.g. said by voice): named at once, no field opened;
    /// cleaned as typed; empty, the title again.
    #[test]
    fn an_agents_rename_names_the_task_at_once() {
        let mut m = model(LONG);
        m.update(Action::TaskName { id: 1, name: " Snooze\nfocus ".into() }.sent_by(Origin::Socket));
        assert_eq!((shown(&m, false), m.field().is_none()), ("Snoozefocus".into(), true));
        m.update(Action::TaskName { id: 1, name: "x".repeat(99) }.sent_by(Origin::Socket));
        assert_eq!(shown(&m, false).chars().count(), crate::inline_input::MAX_NAME);
        m.update(Action::TaskName { id: 1, name: String::new() }.sent_by(Origin::Socket));
        assert_eq!((shown(&m, true), m.tasks.get(1).map(|t| t.renamed)), (LONG.into(), Some(true)));
    }

    #[test]
    fn the_summarizers_name_is_never_written_over_the_users() {
        let mut m = model(LONG);
        rename(&mut m, "Mine");
        m.update(Action::TaskNamed { id: 1, answer: Ok("Theirs".into()) }.sent_by(Origin::System));
        assert_eq!(shown(&m, true), "Mine");
        // ↵ on the summarizer's name unchanged pins nothing: the setting off still draws the title.
        let mut m = model(LONG);
        m.update(Action::TaskNamed { id: 1, answer: Ok("Theirs".into()) }.sent_by(Origin::System));
        rename(&mut m, "Theirs");
        assert_eq!((shown(&m, true), shown(&m, false)), ("Theirs".into(), LONG.into()));
    }

    #[test]
    fn only_the_user_renames_a_task_and_a_task_gone_ends_the_typing() {
        let mut m = model("Fix login");
        m.update(Action::TaskRename { id: 1 }.sent_by(Origin::Socket));
        assert!(m.inline_input.is_none());
        m.update(Action::TaskRename { id: 1 });
        m.update(Action::FieldEdit { edit: Edit::Insert("x".into()) });
        m.update(Action::InlineSubmit.sent_by(Origin::Socket));
        m.update(Action::InlineCancel);
        assert_eq!(shown(&m, true), "Fix login");
        // No such task: nothing typed.
        m.update(Action::TaskRename { id: 9 });
        assert!(m.inline_input.is_none());
        m.update(Action::TaskRename { id: 1 });
        // Dismissed meanwhile, by a client: its row goes, and so does the typing.
        m.update(Action::TaskDismiss { id: 1 }.sent_by(Origin::Socket));
        assert!(m.inline_input.is_none());
    }

    /// Review: New project did the same from a conversation. Esc gives the keys back; the note made takes them.
    #[test]
    fn a_new_projects_name_takes_the_keys_from_the_conversation() {
        use crate::projects::{Add, Project};
        let mut m = super::super::chat::tests::two_live();
        let set = Action::SetProjects { unread: false, on: true, listed: vec![], areas: vec![], ideas: None };
        m.update(set.sent_by(Origin::System));
        m.update(Action::TalkKeys { on: true });
        m.update(Action::ProjectAdd { add: Add::Project });
        assert_eq!(m.field().map(|(of, _)| of), Some("project"));
        m.update(Action::InlineCancel);
        assert_eq!(m.mode(), Mode::Talk);
        m.update(Action::ProjectAdd { add: Add::Project });
        m.update(Action::FieldEdit { edit: Edit::Insert("Atlas".into()) });
        m.update(Action::InlineSubmit);
        let (path, note) = ("/n/projects/atlas".to_string(), Some("/n/projects/atlas/README.md".to_string()));
        let project = Project { path, title: "Atlas".into(), note, modified: 1, front: Default::default() };
        m.update(Action::ProjectMade { area: false, project, stamp: Some([1, 0, 1]) });
        assert!(m.focused.is_some_and(|id| m.viewers.contains_key(&id)));
        assert_eq!(m.mode(), Mode::Normal);
    }

    /// Task 649: with the keyboard in a conversation, as after a click on its row, Rename did nothing.
    /// The name takes the keys, a tab's too; ↵ and Esc give them back, a click elsewhere does not.
    #[test]
    fn rename_from_a_menu_takes_the_keys_from_the_conversation() {
        use crate::list::ListRow;
        use crate::repos::{Repo, RepoDirs};
        use crate::row_menu::MenuOf;
        let mut m = super::super::chat::tests::two_live();
        m.update(Action::ToggleSection { section: crate::model::Section::Tasks });
        let id = m.tasks.list[0].id;
        m.update(Action::TalkKeys { on: true });
        let rename = |m: &mut Model, row: MenuOf| {
            assert_eq!(m.mode(), Mode::Talk);
            m.update(Action::RowMenu {
                row: row.clone(),
                dots: Some(crate::layout::Rect { x: 0., y: 0., w: 1., h: 1. }),
                keys: false,
            });
            m.update(Action::RowMenuChoose { index: Some(0) });
            assert_eq!(m.mode(), Mode::Inline, "{row:?}: no name typed");
            // ⌘↵ and the message's keys are not the conversation's meanwhile.
            assert!(m.talk.as_ref().is_some_and(|talk| talk.open && !talk.keys));
            m.update(Action::TalkKeys { on: true }.sent_by(Origin::Socket));
            assert!(m.talk.as_ref().is_some_and(|talk| !talk.keys), "nor by a client's ⌘L");
        };
        rename(&mut m, ListRow::Task(id).into());
        m.update(Action::FieldEdit { edit: Edit::Insert("Snooze focus".into()) });
        m.update(Action::InlineSubmit);
        assert_eq!(m.tasks.get(id).and_then(|task| task.name.as_deref()), Some("Snooze focus"));
        rename(&mut m, ListRow::Task(id).into());
        m.update(Action::InlineCancel);
        assert_eq!(m.mode(), Mode::Talk);
        let tab = m.tabs[m.active].id;
        rename(&mut m, MenuOf::Tab(tab));
        m.update(Action::InlineCancel);
        // So does a repository's New worktree….
        let app = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![app] });
        m.update(Action::SetRepoDirs { dirs: RepoDirs { worktrees: Some("/wt".into()), ..Default::default() } });
        m.update(Action::ToggleSection { section: crate::model::Section::Repos });
        m.update(Action::TalkKeys { on: true });
        rename(&mut m, ListRow::RepoHead("/code/app".into()).into());
        m.update(Action::InlineCancel);
        m.update(Action::ToggleSection { section: crate::model::Section::Tasks });
        m.update(Action::TalkKeys { on: true });
        rename(&mut m, ListRow::Task(id).into());
        m.update(Action::InlineLeave);
        assert!(m.inline_input.is_none());
        assert_ne!(m.mode(), Mode::Talk);
        // Nor does another name's Esc, later.
        m.update(Action::TaskRename { id });
        m.update(Action::InlineCancel);
        assert_ne!(m.mode(), Mode::Talk);
        // The user's own ⌘L ends the typing and goes to the conversation.
        m.update(Action::TalkKeys { on: true });
        rename(&mut m, ListRow::Task(id).into());
        m.update(Action::TalkKeys { on: true });
        assert_eq!(m.mode(), Mode::Talk);
    }
}
