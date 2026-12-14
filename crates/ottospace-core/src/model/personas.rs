//! The Agents section (`agents` flag): each persona, what it runs and the tasks it works
//! (`docs/ai/agents.md`, step 4). The worker is the default agent; the secretary runs ottospace's
//! own short jobs (`Model::secretary`); then each saved agent, by name.

use serde::Serialize;

use super::Model;
use crate::agents::{self, SECRETARY};
use crate::list::ListRow;
use crate::tasks::TaskId;

/// The persona a task with no `@agent` of a saved agent's works under.
pub const WORKER: &str = "worker";

/// Which persona a row is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Worker,
    Secretary,
    Saved,
}

/// A row of the Agents section.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Persona {
    pub name: String,
    pub kind: Kind,
    /// What it runs: `claude haiku`, `codex gpt-6-astra`; or why it runs nothing.
    pub detail: String,
    /// It runs nothing: the detail says why.
    pub broken: bool,
    /// Its tasks not done, in the list's order.
    pub tasks: Vec<TaskId>,
}

impl Persona {
    /// Its row, then one per task.
    pub fn rows(self) -> Vec<ListRow> {
        std::iter::once(ListRow::Agent(self.name)).chain(self.tasks.into_iter().map(ListRow::Task)).collect()
    }
}

impl Model {
    /// The Agents section's personas: the worker, the secretary, then each saved agent by name.
    /// A task belongs to the saved agent its `@agent` names, else to the worker.
    pub fn personas(&self) -> Vec<Persona> {
        let what = |agent: agents::Agent| match (agent.runner, agent.model) {
            (Some(runner), Some(model)) => (format!("{} {model}", runner.name()), false),
            (Some(runner), None) => (runner.name().to_string(), false),
            (None, _) => ("no runner".to_string(), true),
        };
        let (detail, broken) = what(self.agent(self.default_agent()));
        let worker = Persona { name: WORKER.into(), kind: Kind::Worker, detail, broken, tasks: Vec::new() };
        let (detail, broken) = match self.secretary(false) {
            Ok(one) => (format!("{} {}", one.runner.name(), one.model), false),
            Err(why) => (why, true),
        };
        let secretary = Persona { name: SECRETARY.into(), kind: Kind::Secretary, detail, broken, tasks: Vec::new() };
        // `secretary.md` is the secretary; a `worker.md` is a saved agent until the worker is a persona (step 5).
        let saved = self.saved_agents.iter().filter(|saved| !saved.name.eq_ignore_ascii_case(SECRETARY)).map(|saved| {
            // As it starts: no model of its own takes the default's, if the default's runner is its.
            let start = agents::launch(
                Some(&saved.name),
                self.default_agent(),
                &self.models,
                &self.saved_agents,
                String::new(),
            );
            let (detail, broken) = what(agents::Agent {
                runner: start.as_ref().map(|start| start.runner),
                model: start.and_then(|start| start.model),
            });
            Persona { name: saved.name.clone(), kind: Kind::Saved, detail, broken, tasks: Vec::new() }
        });
        let mut personas: Vec<Persona> = [worker, secretary].into_iter().chain(saved).collect();
        for task in self.tasks.list.iter().filter(|task| task.undone()) {
            // A saved agent's tag (`@secretary` too) is that file's row; any other task the worker's.
            // Its persona, else (filed before personas were kept) its tag.
            let owner = task.persona.as_deref().or(task.agent.as_deref()).filter(|name| self.is_saved(name));
            let mine = |p: &&mut Persona| match owner {
                Some(name) => p.kind != Kind::Worker && p.name.eq_ignore_ascii_case(name),
                None => p.kind == Kind::Worker,
            };
            if let Some(persona) = personas.iter_mut().find(mine) {
                persona.tasks.push(task.id);
            }
        }
        personas
    }

    /// Files `assign` on task `id`, and the saved agent its `@agent` names as its persona.
    pub(super) fn assign(&mut self, id: TaskId, assign: crate::tasks::Assign) {
        let agent = assign.agent.clone();
        self.tasks.assign(id, assign);
        self.tasks.set_persona(id, None);
        if let Some(name) = agent {
            self.file_persona(id, name);
        }
    }

    /// `name` as task `id`'s persona, if it is a saved agent's.
    pub(super) fn file_persona(&mut self, id: TaskId, name: String) {
        if self.is_saved(&name) {
            self.tasks.set_persona(id, Some(name));
        }
    }

    /// `name` is a saved agent's, as a tag reads it: a runner or its model never is.
    pub(super) fn is_saved(&self, name: &str) -> bool {
        agents::read(name, &self.models).runner.is_none()
            && self.saved_agents.iter().any(|saved| saved.name.eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Saved;
    use crate::features::Feature;
    use crate::model::{Action, Origin, Section};
    use crate::tasks::{Assign, State};

    fn add(m: &mut Model, title: &str, agent: Option<&str>) {
        let assign = Assign { agent: agent.map(str::to_string), ..Assign::default() };
        m.update(Action::TaskAdd { title: title.into(), priority: 3, state: State::Running, tab: None, assign });
    }

    #[test]
    fn each_persona_lists_what_it_runs_and_its_tasks_the_worker_the_rest() {
        let mut m = Model::default();
        let saved = vec![
            Saved::new("bob".into(), Some("codex"), Some("gpt-6-astra"), "Be Bob."),
            Saved::new("Secretary".into(), Some("claude"), Some("sonnet"), ""),
            Saved::new("ana".into(), None, None, ""),
            Saved::new("worker".into(), Some("codex"), None, ""),
        ];
        m.update(Action::SetSavedAgents { saved }.sent_by(Origin::System));
        add(&mut m, "untagged", None);
        add(&mut m, "review", Some("Bob"));
        add(&mut m, "a model", Some("claude-opus-5-5"));
        add(&mut m, "tidy", Some("secretary"));
        add(&mut m, "a saved worker's", Some("worker"));
        let rows: Vec<_> = m.personas().into_iter().map(|p| (p.name, p.kind, p.detail, p.broken, p.tasks)).collect();
        assert_eq!(
            rows,
            [
                ("worker".into(), Kind::Worker, "claude".into(), false, vec![1, 3]),
                ("secretary".into(), Kind::Secretary, "claude sonnet".into(), false, vec![4]),
                ("bob".into(), Kind::Saved, "codex gpt-6-astra".into(), false, vec![2]),
                ("ana".into(), Kind::Saved, "no runner".into(), true, vec![]),
                // `worker.md` runs what it names: its tasks are its own, not the default's.
                ("worker".into(), Kind::Saved, "codex".into(), false, vec![5]),
            ]
        );
        // Filed for a saved agent: its persona; a runner's tag, none.
        let persona = |m: &Model, id| m.tasks.get(id).and_then(|task| task.persona.clone());
        assert_eq!(
            (persona(&m, 2), persona(&m, 3), persona(&m, 4)),
            (Some("Bob".into()), None, Some("secretary".into()))
        );
        // A done task is no persona's.
        m.update(Action::TaskDone { id: 2 });
        assert!(m.personas().iter().all(|p| !p.tasks.contains(&2)));
    }

    /// The agent picker lists personas first: the default, the saved agents, then each runner.
    #[test]
    fn the_agent_picker_lists_the_default_then_the_saved_agents_then_the_runners() {
        let mut m = Model::default();
        let saved = vec![Saved::new("bob".into(), Some("codex"), None, "")];
        m.update(Action::SetSavedAgents { saved }.sent_by(Origin::System));
        m.known.names.agents = vec!["bob".into()];
        let names: Vec<String> = m.picker_rows('@').into_iter().map(|row| row.name).collect();
        assert_eq!(names[..3], ["claude", "bob", "claude-fable-5-2"]);
    }

    #[test]
    fn the_section_is_behind_its_flag_before_routines_and_its_rows_are_agents_then_their_tasks() {
        let mut m = Model::default();
        add(&mut m, "untagged", None);
        assert!(m.sections().contains(&Section::Agents));
        let at = |s| crate::model::zones::SECTIONS.iter().position(|x| *x == s);
        assert_eq!((at(Section::Tasks), at(Section::Agents), at(Section::Routines)), (Some(2), Some(3), Some(4)));
        m.update(Action::ToggleSection { section: Section::Agents });
        assert_eq!(m.sidebar, Some(Section::Agents));
        let rows = m.list_rows();
        let agent = |name: &str| ListRow::Agent(name.into());
        assert_eq!(rows, [agent("worker"), ListRow::Task(1), agent("secretary")]);

        // A task's dismiss from the section is taken back there.
        m.update(Action::TaskDismiss { id: 1 });
        m.update(Action::ListUndo);
        assert!(m.personas()[0].tasks.contains(&1));

        // The flag off: no cell, no section.
        let off = crate::features::Features::all().with(Feature::Agents, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert!(!m.sections().contains(&Section::Agents) && m.sidebar.is_none());
    }
}
