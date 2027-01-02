//! The bar over an agent's file (`docs/ai/agents.md`): its runner, model and effort, each a menu
//! whose pick rewrites the file's frontmatter. The change goes into its
//! text, unsaved, undone by ⌘Z; the shell writes a file not typed into. Only the user picks.

use super::{Effect, Kind, Model, PaneId};
use crate::front::{self, Field};
use crate::runner::RunnerId;

/// Why a client may not open or take the bar's menus.
pub(crate) const USERS_ALONE: &str = "only the user changes an agent's file";

/// What an agent's file runs, as its bar shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrontNow {
    pub runner: Option<RunnerId>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl Model {
    /// Viewer `pane`'s file, if it is an agent's: `<agents folder>/<name>.md`, never a memory's
    /// (`<name>.memory.md`). Its path and name.
    fn front_file(&self, pane: PaneId) -> Option<(String, String)> {
        let Kind::File { path } = &self.pane(pane)?.kind else { return None };
        self.viewers.get(&pane)?;
        let (dir, file) = path.rsplit_once('/').filter(|(_, file)| !crate::memory::is_memory_file(file))?;
        let name = crate::projects::md_stem(file).filter(|name| crate::agents::is_name(name))?;
        (Some(dir) == self.agents_dir.as_deref()).then(|| (path.clone(), name.to_string()))
    }

    /// The bar over viewer `pane`, if it shows an agent's file: what its text says now (with
    /// unsaved changes, those), else what the agents folder read. None while its text is not
    /// plain (`front::plain`): a list or a comment is edited by hand.
    pub fn agent_front(&self, pane: PaneId) -> Option<FrontNow> {
        let (path, name) = self.front_file(pane)?;
        if let Some(doc) = self.doc(pane) {
            let text = doc.buffer.text();
            if !front::plain(text) {
                return None;
            }
            let model = front::value(text, "model");
            let saved = crate::agents::Saved::new(name, front::value(text, "runner").as_deref(), model.as_deref(), "");
            let effort = front::value(text, "effort").filter(|level| crate::agents::is_effort(level));
            return Some(FrontNow { runner: saved.runner, model: saved.model, effort: effort.or(saved.effort) });
        }
        let file = path.rsplit('/').next().unwrap_or_default();
        let saved = self.saved_agents.iter().find(|saved| saved.file.eq_ignore_ascii_case(file));
        Some(saved.map_or_else(FrontNow::default, |saved| FrontNow {
            runner: saved.runner,
            model: saved.model.clone(),
            effort: saved.effort.clone(),
        }))
    }

    /// What `field`'s menu over viewer `pane` offers, in order: a runner each; the runner's default
    /// (None) then its models; the default then the levels its model takes.
    pub(crate) fn front_choices(&self, pane: PaneId, field: Field) -> Vec<Option<String>> {
        let Some(now) = self.agent_front(pane) else { return Vec::new() };
        let listed: Vec<String> = match (field, now.runner) {
            (Field::Runner, _) => RunnerId::ALL.iter().map(|runner| runner.name().to_string()).collect(),
            (_, None) => Vec::new(),
            (Field::Model, Some(runner)) => self.models.of(runner).to_vec(),
            (Field::Effort, Some(runner)) => self.models.levels(runner, now.model.as_deref()),
        };
        let default = (field != Field::Runner).then_some(None);
        default.into_iter().chain(listed.into_iter().map(Some)).collect()
    }

    /// `field`'s value as its bar shows it: `codex`, `opus-5.5`, `high`; `default` for none.
    pub fn front_shown(&self, pane: PaneId, field: Field) -> Option<String> {
        let now = self.agent_front(pane)?;
        let value = match field {
            Field::Runner => now.runner.map(|runner| runner.name().to_string()),
            Field::Model => now.model.map(|id| crate::sessions::short_model(&id).unwrap_or(id)),
            Field::Effort => now.effort,
        };
        Some(value.unwrap_or_else(|| "default".into()))
    }

    /// The label of choice `at` of `field`'s menu, its value now checked: `✓ codex`, `default`.
    pub(crate) fn front_label(&self, pane: PaneId, field: Field, at: u8) -> String {
        let Some(choice) = self.front_choices(pane, field).into_iter().nth(usize::from(at)) else {
            return String::new();
        };
        let now = self.agent_front(pane).unwrap_or_default();
        let on = match field {
            Field::Runner => choice.as_deref() == now.runner.map(RunnerId::name),
            Field::Model => choice == now.model,
            Field::Effort => choice == now.effort,
        };
        let shown = match (&choice, field) {
            (None, _) => "default".to_string(),
            (Some(id), Field::Model) => crate::sessions::short_model(id).unwrap_or_else(|| id.clone()),
            (Some(value), _) => value.clone(),
        };
        format!("{}{shown}", if on { "✓ " } else { "" })
    }

    /// The user's pick of choice `at` of `field`'s menu over viewer `pane`: that key of the file's
    /// frontmatter set to it, the rest kept. Another runner drops a model it lacks; a level the
    /// new runner or model does not take goes. A model's pick writes its runner too, as the model's
    /// id alone names none. The value it has already: nothing.
    pub(crate) fn front_pick(&mut self, pane: PaneId, field: Field, at: u8, effects: &mut Vec<Effect>) {
        let Some(value) = self.front_choices(pane, field).into_iter().nth(usize::from(at)) else { return };
        let Some(((path, _), now)) = self.front_file(pane).zip(self.agent_front(pane)) else { return };
        let FrontNow { mut runner, mut model, mut effort } = now.clone();
        match field {
            Field::Runner => runner = value.as_deref().and_then(RunnerId::named),
            Field::Model => model = value.clone(),
            Field::Effort => effort = value.clone(),
        }
        if (runner, &model, &effort) == (now.runner, &now.model, &now.effort) {
            return;
        }
        let mut sets = vec![(field, value)];
        if field == Field::Model {
            sets.push((Field::Runner, runner.map(|runner| runner.name().to_string())));
        }
        if field == Field::Runner
            && model.as_ref().is_some_and(|id| !runner.is_some_and(|r| self.models.of(r).contains(id)))
        {
            model = None;
            sets.push((Field::Model, None));
        }
        let takes = runner.map(|runner| self.models.levels(runner, model.as_deref())).unwrap_or_default();
        if field != Field::Effort && effort.as_ref().is_some_and(|level| !takes.contains(level)) {
            effort = None;
            sets.push((Field::Effort, None));
        }
        // An editable viewer: into its text, unsaved, one undo step. Else the shell writes it.
        let text = self.doc(pane).filter(|_| self.viewers.get(&pane).is_some_and(|v| v.types()));
        match text.map(|doc| &doc.buffer) {
            Some(buffer) => {
                let now = front::apply(buffer.text(), &sets);
                let (range, with) = buffer.turned_into(&now);
                self.viewer_replace(pane, range, with, effects);
            }
            None => {
                // As written, until the agents folder is read again: the next pick starts from it.
                let file = path.rsplit('/').next().unwrap_or_default();
                if let Some(saved) = self.saved_agents.iter_mut().find(|saved| saved.file.eq_ignore_ascii_case(file)) {
                    if model != now.model {
                        saved.models = model.clone();
                    }
                    (saved.runner, saved.model, saved.effort) = (runner, model, effort);
                }
                effects.push(Effect::AgentFront { path, sets });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};
    use crate::row_menu::MenuOf;

    const BOB: &str = "/made/up/agents/bob.md";

    /// A model with Bob's file (Claude, no model) in a viewer: its pane.
    fn bob() -> (Model, PaneId) {
        let mut m = Model::default();
        let saved = vec![crate::agents::Saved::new("bob".into(), Some("claude"), None, "Be Bob.")];
        let dir = Some("/made/up/agents".to_string());
        m.update(Action::SetSavedAgents { saved, dir }.sent_by(Origin::System));
        m.update(Action::AgentOpen { name: "@bob".into(), memory: false }.sent_by(Origin::User));
        let pane = m.focused.unwrap();
        (m, pane)
    }

    fn pick(m: &mut Model, pane: PaneId, field: Field, label: &str) -> Vec<Effect> {
        m.update(Action::RowMenu { row: MenuOf::Front(pane, field), dots: None, keys: false }.sent_by(Origin::User));
        let items = m.row_menu().map(|(_, items)| items).unwrap_or_default();
        let at = items.iter().position(|item| m.menu_label(*item).trim_start_matches("✓ ") == label);
        let index = Some(at.unwrap_or_else(|| panic!("no {label}")));
        m.update(Action::RowMenuChoose { index }.sent_by(Origin::User))
    }

    #[test]
    fn an_agents_memory_has_no_bar() {
        let (mut m, _) = bob();
        m.update(Action::AgentOpen { name: "@bob".into(), memory: true }.sent_by(Origin::User));
        let pane = m.focused.unwrap_or_default();
        assert!(m.pane(pane).is_some_and(|p| p.kind == Kind::File { path: "/made/up/agents/bob.memory.md".into() }));
        assert_eq!(m.agent_front(pane), None);
    }

    #[test]
    fn the_bar_over_an_agents_file_picks_its_runner_model_and_effort() {
        let (mut m, pane) = bob();
        assert_eq!(m.front_shown(pane, Field::Runner).as_deref(), Some("claude"));
        assert_eq!(m.front_shown(pane, Field::Model).as_deref(), Some("default"));
        // Its runner's models and levels, each after the default.
        let models = m.front_choices(pane, Field::Model);
        assert_eq!(models[0], None);
        assert!(models[1..].iter().all(|id| id.as_deref().is_some_and(|id| id.starts_with("claude-"))));
        assert_eq!(m.front_choices(pane, Field::Effort)[1].as_deref(), Some("low"));
        // A client opens no menu of it.
        let row = MenuOf::Front(pane, Field::Runner);
        assert_eq!(m.refusal(&Action::RowMenu { row, dots: None, keys: false }, Origin::Socket), Some(USERS_ALONE));
        // Its text not read into the editor: the shell writes it, the rest of the file as it was.
        let wrote = pick(&mut m, pane, Field::Runner, "codex");
        // Shown as written at once: the folder is read again later.
        assert_eq!(m.front_shown(pane, Field::Runner).as_deref(), Some("codex"));
        let sets = vec![(Field::Runner, Some("codex".into()))];
        assert_eq!(wrote, [Effect::AgentFront { path: BOB.into(), sets }]);
        assert_eq!(m.row_menu().map(|(_, items)| items), None, "closed");
        // Its own runner again: nothing written.
        assert!(!pick(&mut m, pane, Field::Runner, "codex").iter().any(|e| matches!(e, Effect::AgentFront { .. })));
    }

    #[test]
    fn a_pick_in_an_editable_agent_file_is_an_unsaved_change_and_another_runner_drops_its_model() {
        let (mut m, pane) = bob();
        let text = "---\nrunner: claude\nmodel: claude-opus-5-5\neffort: max\n---\n\nBe Bob.\n";
        let read = crate::viewer::Read::Shown { lines: 7 };
        m.update(Action::ViewerRead { pane, path: BOB.into(), read }.sent_by(Origin::System));
        m.update(
            Action::ViewerText { pane, path: BOB.into(), file: BOB.into(), text: text.into(), stamp: None }
                .sent_by(Origin::System),
        );
        assert_eq!(m.front_shown(pane, Field::Model).as_deref(), Some("opus-5.5"));
        let effects = pick(&mut m, pane, Field::Runner, "codex");
        assert!(!effects.iter().any(|e| matches!(e, Effect::AgentFront { .. })), "nothing written");
        // Codex lacks Opus and `max`: both gone; the body as it was; unsaved.
        assert_eq!(
            m.doc(pane).map(|doc| doc.buffer.text().to_string()).as_deref(),
            Some("---\nrunner: codex\n---\n\nBe Bob.\n")
        );
        assert!(m.viewer_dirty(pane));
        pick(&mut m, pane, Field::Effort, "high");
        assert_eq!(m.front_shown(pane, Field::Effort).as_deref(), Some("high"));
        // ⌘Z takes back one pick at a time.
        m.update(Action::ViewerKey { key: "cmd-z".into() });
        assert_eq!(m.front_shown(pane, Field::Effort).as_deref(), Some("default"));
        m.update(Action::ViewerKey { key: "cmd-z".into() });
        assert_eq!(m.doc(pane).map(|doc| doc.buffer.text().to_string()).as_deref(), Some(text));
        assert!(!m.viewer_dirty(pane));
    }
}
