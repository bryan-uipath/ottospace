//! The new-task box's name picker (`pickers::NAME`): what a new app, routine or agent is called. An app's is any
//! line; a routine's or agent's is its file's, written as one (`CI check` → `ci-check`) and one not taken.

use super::Model;
use super::personas::WORKER;
use crate::agents;
use crate::edit::Field;
use crate::inline_input::InlineInput;
use crate::runner::RunnerId;

/// A file's name of what was typed: lowercase words joined by hyphens. e.g. `CI check!` → `ci-check`.
fn file_name(typed: &str) -> String {
    let words = typed.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let mut name = words.collect::<Vec<_>>().join("-").to_ascii_lowercase();
    name.truncate(agents::MAX_MODEL);
    name.trim_end_matches('-').to_string()
}

/// Why no new agent is called `name`: a tag reads it as another. None: it may be.
fn agent_refused(name: &str) -> Option<String> {
    // `secretary` was the briefer's name.
    let built_in = [WORKER, "secretary"].into_iter().chain(agents::BUILTIN).any(|built_in| built_in == name);
    if built_in || RunnerId::named(name).is_some() {
        return Some(format!("{name} is an agent already: pick another name"));
    }
    if agents::typed(name).is_some() {
        return Some(format!("{name} reads as a model: pick another name"));
    }
    (!name.starts_with(|c: char| c.is_ascii_lowercase())).then(|| "an agent's name starts with a letter".into())
}

impl Model {
    /// The box makes a thing with a name: a new app, routine or agent.
    pub(crate) fn box_names(&self) -> bool {
        let agent = self.compose_agent.as_ref().is_some_and(String::is_empty);
        self.quick.is_none() && (self.compose_applet || self.compose_routine || agent)
    }

    /// What ↵ does in a box that is not a task's, as its button says: none, `Start`.
    pub fn box_does(&self) -> Option<&'static str> {
        match self.compose_agent.as_deref() {
            _ if self.compose_applet => Some("Create app"),
            _ if self.compose_routine => Some("Create routine"),
            Some("") => Some("Create agent"),
            // Its row's ✎ word: nothing new is made.
            Some(_) => Some("Customize agent"),
            None => None,
        }
    }

    /// The name picker: its field, the user's alone, over the box.
    pub(super) fn name_type(&mut self) {
        if self.box_names() && self.by_user && self.composing() {
            self.inline_input =
                Some(InlineInput::Name { text: Field::new(&self.compose_name, crate::applets::MAX_NAME) });
        }
    }

    /// The name typed is kept (none: named from what it does), and the keyboard is the line's again. One that will
    /// not do is said at once, and at ↵.
    pub(crate) fn name_typed(&mut self) {
        let Some(InlineInput::Name { text }) = &self.inline_input else { return };
        let typed = crate::spoken::one_line(text.text());
        self.inline_input = None;
        let file = Some(file_name(&typed)).filter(|name| !name.is_empty() && !self.compose_applet);
        // As typed where no file's name is left of it: it is shown, and refused.
        self.compose_name = file.unwrap_or(typed);
        // An app's is never refused: what its box says stays.
        if !self.compose_applet {
            self.compose_note = self.name_refused();
        }
    }

    /// The name's field goes with its box, whoever closed it.
    pub(super) fn settle_name(&mut self) {
        let boxed = self.compose_modal() && self.box_names();
        if matches!(self.inline_input, Some(InlineInput::Name { .. })) && !boxed {
            self.inline_input = None;
        }
    }

    /// Why the box's name will not do: another has it, or an agent's tag would read as something else.
    pub(super) fn name_refused(&self) -> Option<String> {
        let name = Some(self.compose_name.as_str()).filter(|name| !name.is_empty() && self.box_names())?;
        if self.compose_applet {
            return None;
        }
        if file_name(name).is_empty() {
            return Some("its name takes letters a to z, digits and hyphens".into());
        }
        let taken = |kind: &str| Some(format!("{kind} is named {name} already: pick another name"));
        if self.compose_routine {
            // Two repositories' `ci` are two routines (`Routines::set`).
            let at = self.box_read().routine_dir();
            return if self.routines.has(self.routine_repo(at.as_ref()), name) { taken("a routine") } else { None };
        }
        if self.is_saved(name) { taken("an agent") } else { agent_refused(name) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Edit;
    use crate::model::pickers::NAME;
    use crate::model::{Action, Effect, Origin};
    use crate::talk::Subject;

    fn shown(m: &Model) -> Vec<String> {
        m.compose_shown().into_iter().map(|shown| shown.label).collect()
    }

    /// Types `words` in the name picker's field and keeps them.
    fn name(m: &mut Model, words: &str) {
        m.compose_name.clear();
        m.update(Action::ComposePicker { mark: Some(NAME) });
        m.update(Action::FieldEdit { edit: Edit::Insert(words.into()) });
        m.update(Action::InlineSubmit);
        assert!(m.composing(), "the line has the keyboard again");
    }

    /// What the agent started by `effects` was told.
    fn told(effects: &[Effect]) -> String {
        let told = effects.iter().find_map(|effect| match effect {
            Effect::StartAgent { task: Subject::Task(_), start: agents::Start::New(launch), .. } => {
                launch.instructions.clone()
            }
            _ => None,
        });
        told.expect("its agent starts, told how")
    }

    fn routines() -> Model {
        let mut m = Model::default();
        let routine = |name: &str, repo: Option<&str>| crate::routines::Routine {
            file: format!("/r/{name}.md"),
            repo: repo.map(String::from),
            ..crate::routines::tests::cron(name, None)
        };
        let listed = vec![routine("ci", None), routine("tidy", Some("/code/app"))];
        let set = Action::SetRoutines { dir: Some("/r".into()), listed, broken: Vec::new() };
        m.update(set.sent_by(Origin::System));
        let repo = crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
        m
    }

    #[test]
    fn a_new_routine_takes_a_name_as_its_files_and_not_one_of_its_group() {
        let mut m = routines();
        m.update(Action::RoutineNew);
        assert_eq!(m.box_does(), Some("Create routine"));
        assert_eq!(m.compose_pickers()[..3], [NAME, '>', '@']);
        assert_eq!(shown(&m)[..2], ["name", "Global"]);
        let rows: Vec<_> = m.picker_rows('>').into_iter().map(|row| row.name).collect();
        assert_eq!(rows, ["app", "Global"], "as a new app's, and the sections'");
        m.update(Action::ComposePicker { mark: Some('>') });
        let at = m.picker_menu().and_then(|menu| menu.selected);
        assert_eq!(at, Some(1), "on Global, the one ↵ uses now");
        m.update(Action::ComposePicker { mark: Some('>') });
        assert_eq!(m.compose_where(), None, "⌥⌘N has nothing to switch");

        name(&mut m, "CI");
        assert_eq!(m.compose_note(), Some("a routine is named ci already: pick another name"));
        m.update(Action::FieldEdit { edit: Edit::Insert("weekdays 9am: check CI".into()) });
        assert_eq!(m.update(Action::ComposeSubmit { open: true }), [], "nothing is filed under a name taken");
        assert!(m.compose.is_some() && m.compose_note().is_some());

        // A repository's own `ci` is another routine.
        m.update(Action::ComposePick { mark: '>', name: Some("app".into()) });
        assert_eq!(m.name_refused(), None);
        name(&mut m, "Tidy");
        assert!(m.compose_note().is_some_and(|note| note.contains("tidy")));
        name(&mut m, "CI check!");
        assert_eq!((m.compose_note(), shown(&m)[..2].join(" ")), (None, "ci-check app".into()));

        // Put aside and back, it is still named.
        m.update(Action::ComposeAside);
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!(m.compose_name, "ci-check");
        let told = told(&m.update(Action::ComposeSubmit { open: true }));
        assert!(told.contains("The user named it ci-check: write /r/-code-app/ci-check.md"), "{told}");
        // Kept with its task, for a start after a restart; the next box has none.
        assert_eq!(m.tasks.list.last().and_then(|task| task.draft_name.as_deref()), Some("ci-check"));
        assert!(m.compose_name.is_empty());
        m.update(Action::OpenCompose { text: "a task".into() });
        assert_eq!((m.box_does(), m.box_names()), (None, false));
    }

    #[test]
    fn a_new_agent_takes_a_name_a_tag_can_name_and_a_customized_one_keeps_its_own() {
        let mut m = Model::default();
        let bob = agents::Saved::new("Bob".into(), Some("claude"), None, "");
        m.update(Action::SetSavedAgents { saved: vec![bob], dir: Some("/a".into()) }.sent_by(Origin::System));
        m.update(Action::AgentDraft { name: Some("bob".into()) });
        assert!(!m.compose_pickers().contains(&NAME));
        assert_eq!(m.box_does(), Some("Customize agent"));
        m.update(Action::ComposePicker { mark: Some(NAME) });
        assert!(m.inline_input.is_none());
        m.update(Action::CloseCompose);

        m.update(Action::AgentDraft { name: None });
        assert_eq!((m.compose_pickers()[0], m.box_does()), (NAME, Some("Create agent")));
        for (typed, note) in [
            ("bob", "an agent is named bob already"),
            ("Worker", "worker is an agent already"),
            ("claude", "claude is an agent already"),
            ("codex gpt 9", "codex-gpt-9 reads as a model"),
            ("2nd eye", "starts with a letter"),
            ("茶", "letters a to z"),
        ] {
            name(&mut m, typed);
            assert!(m.compose_note().is_some_and(|said| said.contains(note)), "{typed}: {:?}", m.compose_note());
        }
        // None of it a file's name: shown as typed, and nothing is filed under it.
        assert_eq!(shown(&m)[0], "茶");
        m.update(Action::FieldEdit { edit: Edit::Insert("reviews ".into()) });
        assert_eq!(m.update(Action::ComposeSubmit { open: true }), []);
        assert!(m.compose.is_some() && m.compose_note().is_some_and(|said| said.contains("letters a to z")));
        name(&mut m, "Deep reviewer");
        assert_eq!((m.compose_note(), m.compose_name.as_str()), (None, "deep-reviewer"));
        m.update(Action::FieldEdit { edit: Edit::Insert("pull requests".into()) });
        let told = told(&m.update(Action::ComposeSubmit { open: true }));
        assert!(told.contains("The user named it deep-reviewer: write /a/deep-reviewer.md"), "{told}");
    }

    #[test]
    fn tab_goes_from_the_name_on_to_the_next_picker_and_back() {
        let mut m = routines();
        m.update(Action::RoutineNew);
        let open = |m: &Model| m.compose_picker.as_ref().map(|(mark, _)| *mark);
        m.update(Action::ComposeComplete);
        assert!(m.field().is_some_and(|(of, _)| of == "name"));
        m.update(Action::FieldEdit { edit: Edit::Insert("CI check".into()) });
        m.update(Action::ComposePickerStep { delta: 1 });
        assert_eq!((open(&m), m.compose_name.as_str()), (Some('>'), "ci-check"), "kept, and on");
        m.update(Action::ComposePickerStep { delta: -1 });
        assert!(m.field().is_some_and(|(of, _)| of == "name"));
        m.update(Action::ComposePickerStep { delta: -1 });
        assert!(m.composing() && open(&m).is_none(), "before the first is the line");
        // With no words yet, a client may not close the box over it.
        m.update(Action::ComposeEscape.sent_by(Origin::Socket));
        assert_eq!((m.compose.is_some(), m.compose_name.as_str()), (true, "ci-check"));
    }

    #[test]
    fn a_name_is_checked_where_the_folder_taken_files_it() {
        let mut m = routines();
        m.update(Action::RoutineNew);
        m.update(Action::FieldEdit { edit: Edit::Insert("check ~/x/ ".into()) });
        m.update(Action::ComposePick { mark: '>', name: Some("app".into()) });
        name(&mut m, "ci");
        assert_eq!(m.name_refused(), None, "app has no ci");
        // A folder of no repository's: the file is global, whatever is picked.
        let taken = |place: &str| super::super::Taken { typed: "~/x/".into(), place: place.into(), repo: None };
        m.compose_folder = Some(taken("/Users/me/x"));
        assert!(m.name_refused().is_some() && shown(&m)[1] == "Global", "{:?}", shown(&m));
        m.compose_folder = Some(taken("/code/app"));
        assert_eq!((m.name_refused(), shown(&m)[1].as_str()), (None, "~/x/"), "in app, as typed");
    }

    #[test]
    fn a_file_takes_its_name_whatever_the_case_of_its_md() {
        let mut m = routines();
        m.routines.listed[0].file = "/r/Nightly.MD".into();
        assert!(
            m.routines.has(None, "nightly") && m.routines.has(None, "ci") && !m.routines.has(Some("/code/app"), "ci")
        );
    }

    #[test]
    fn a_name_goes_with_a_quick_note_opened_over_its_box() {
        let mut m = Model::default();
        m.update(Action::AppletNew);
        m.compose_name = "Tea".into();
        m.quick_open(0, String::new(), None, &mut Vec::new());
        assert!(m.quick.is_some() && m.compose_name.is_empty());
    }
}
