//! The Skills section: each skill the agents can load, as the shell last read
//! it (`ottospace-routines::skills`): the global ones in the user's home and the current
//! workspace's folder, by scope then runner. Read-only: a row opens its `SKILL.md` in a viewer.

use serde::Serialize;

use crate::runner::RunnerId;

/// The most skills listed: folders are input.
pub const MAX_SKILLS: usize = 1000;
/// The longest name or description kept, in characters.
const MAX_TEXT: usize = 300;

/// Whose folder a skill is in, in the section's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    /// `.agents/skills`: any agent's.
    Agents,
    /// `.claude/skills`.
    Claude,
    /// `.codex/skills`.
    Codex,
    /// Skills an installed Claude Code plugin brings.
    Plugins,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::Agents => "Agents",
            Group::Claude => "Claude",
            Group::Codex => "Codex",
            Group::Plugins => "Claude plugins",
        }
    }
}

/// The current workspace's folder, or the user's home.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Workspace,
    Global,
}

/// One skill: a folder with a `SKILL.md`.
#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    /// Its frontmatter's `name`, else its folder's; a plugin's as `plugin:name`.
    pub name: String,
    pub description: String,
    /// Whose folder it is in.
    pub runner: Group,
    pub scope: Scope,
    /// Its folder as listed, links not resolved: the row's identity (a linked skill is listed
    /// under each runner that sees it, one file).
    pub at: String,
    /// Its `SKILL.md`, absolute, links resolved: what a row opens.
    pub file: String,
    /// The folder it really is in, when it is listed through a link: `~/.agents/skills/archify`.
    pub source: Option<String>,
    /// Why its `SKILL.md` did not read, if it did not.
    pub why: Option<String>,
}

/// The section's list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skills {
    /// There is a home to read: the section shows (flag on).
    pub on: bool,
    /// The workspace folder the list is of, if any.
    pub dir: Option<String>,
    pub listed: Vec<Skill>,
    /// The groups folded under their heading: a workspace's by its folder, Global as None.
    pub folded: Vec<Option<String>>,
}

/// A skill of `skills.list()` (`api.ts`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Listed {
    pub name: String,
    pub description: String,
    pub folder: Group,
    pub scope: Scope,
    /// Those that load it, by name.
    pub runners: Vec<&'static str>,
    pub file: String,
    pub source: Option<String>,
    pub error: Option<String>,
}

/// What was read of `dir` and the home, in the section's order, as `skills.list()` gives it.
pub fn listed(dir: Option<String>, read: Vec<Skill>) -> Vec<Listed> {
    let mut skills = Skills::default();
    skills.set(dir, read);
    let one = |skill: Skill| Listed {
        name: skill.name,
        description: skill.description,
        folder: skill.runner,
        scope: skill.scope,
        runners: RunnerId::ALL.into_iter().filter(|id| loads(Some(*id), skill.runner)).map(RunnerId::name).collect(),
        file: skill.file,
        source: skill.source,
        error: skill.why,
    };
    skills.listed.into_iter().map(one).collect()
}

/// A row as the state gives it: never a name, description or path.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    /// Whose folder it is in.
    pub runner: Group,
    pub scope: Scope,
    /// Listed through a link: drawn dimmed.
    pub linked: bool,
    /// Its `SKILL.md` did not read.
    pub broken: bool,
}

impl Skills {
    /// A read: text cleaned, at most `MAX_SKILLS`, in the section's order.
    pub fn set(&mut self, dir: Option<String>, mut listed: Vec<Skill>) {
        for skill in &mut listed {
            skill.name = clean(&skill.name);
            skill.description = clean(&skill.description);
            skill.why = skill.why.as_deref().map(clean);
        }
        // The workspace's before the global ones, then by runner, then by name.
        listed.sort_by_key(|s| (s.scope, s.runner, s.name.to_lowercase(), s.at.clone()));
        listed.truncate(MAX_SKILLS);
        (self.dir, self.listed) = (dir, listed);
    }

    /// Whether `scope`'s skills are folded under its heading.
    pub fn is_folded(&self, scope: Scope) -> bool {
        self.folded.contains(&self.fold_key(scope))
    }

    /// Folds `scope` under its heading, or unfolds it.
    pub fn fold(&mut self, scope: Scope) {
        let key = self.fold_key(scope);
        match self.folded.iter().position(|f| *f == key) {
            Some(at) => drop(self.folded.remove(at)),
            None => self.folded.push(key),
        }
    }

    /// What a fold is kept by: the workspace's folder, so another repository's group is not folded too.
    fn fold_key(&self, scope: Scope) -> Option<String> {
        match scope {
            Scope::Workspace => self.dir.clone(),
            Scope::Global => None,
        }
    }

    /// List mode's rows: each scope's heading, then its skills unless it is folded.
    pub fn list_rows(&self) -> Vec<crate::list::ListRow> {
        use crate::list::ListRow;
        let mut rows = Vec::new();
        for (at, skill) in self.listed.iter().enumerate() {
            if at == 0 || self.listed[at - 1].scope != skill.scope {
                rows.push(ListRow::SkillGroup(skill.scope));
            }
            if !self.is_folded(skill.scope) {
                rows.push(ListRow::Skill(skill.at.clone()));
            }
        }
        rows
    }

    pub fn rows(&self) -> Vec<Row> {
        let row =
            |s: &Skill| Row { runner: s.runner, scope: s.scope, linked: s.source.is_some(), broken: s.why.is_some() };
        self.listed.iter().map(row).collect()
    }
}

/// Whether `runner` loads the skills of `group`'s folders (`RunnerSpec::skills`). None: a saved
/// agent whose file names no runner, which starts nothing: any.
pub fn loads(runner: Option<crate::runner::RunnerId>, group: Group) -> bool {
    runner.is_none_or(|runner| runner.spec().skills.contains(&group))
}

impl crate::model::Model {
    /// The runner the line in the new-task box starts (its `@agent`, else the default): whose
    /// skills `$skill` offers. None: a saved agent.
    pub(crate) fn compose_runner(&self) -> Option<crate::runner::RunnerId> {
        self.agent_runner(self.compose_draft().and_then(|draft| draft.agent).as_deref())
    }

    /// The runner `agent` starts, none named: the default's. None: a saved agent.
    pub fn agent_runner(&self, agent: Option<&str>) -> Option<crate::runner::RunnerId> {
        self.agent(agent.unwrap_or(self.default_agent())).runner
    }

    /// The workspace's folder (its skills, its Changes): the shown tab's checkout,
    /// else its space's default worktree, else its task's.
    pub fn workspace_folder(&self) -> Option<&str> {
        let tab = self.tabs.get(self.active)?;
        let own = tab.folder.as_deref().filter(|path| self.repo_listed(path));
        let space = || self.space_worktree(&tab.space);
        own.or_else(space).or_else(|| self.task_worktree(tab.space.task()?))
    }
}

/// Text read from a file, for a row: no control characters, at most `MAX_TEXT`.
pub(crate) fn clean(text: &str) -> String {
    crate::ax::truncate(&crate::spoken::one_line(text), MAX_TEXT)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn skill(name: &str, runner: Group, scope: Scope) -> Skill {
        let (at, file) = (format!("/{runner:?}/{name}"), format!("/s/{name}/SKILL.md"));
        Skill { name: name.into(), description: String::new(), runner, scope, at, file, source: None, why: None }
    }

    #[test]
    fn skills_are_the_workspaces_first_then_by_group_then_by_name() {
        let mut skills = Skills::default();
        let listed = vec![
            skill("zeta", Group::Claude, Scope::Global),
            skill("x:b", Group::Plugins, Scope::Global),
            skill("Beta", Group::Claude, Scope::Global),
            skill("ws", Group::Claude, Scope::Workspace),
            skill("codex", Group::Codex, Scope::Global),
            skill("any", Group::Agents, Scope::Global),
        ];
        skills.set(Some("/r".into()), listed);
        let names: Vec<&str> = skills.listed.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["ws", "any", "Beta", "zeta", "codex", "x:b"]);
        assert_eq!(skills.dir.as_deref(), Some("/r"));
    }

    #[test]
    fn text_is_cleaned_and_a_row_says_linked_and_broken() {
        let mut skills = Skills::default();
        let mut linked = skill("a\u{7}b", Group::Codex, Scope::Global);
        linked.description = "  one\nline  ".into();
        linked.source = Some("/x".into());
        let mut broken = skill("c", Group::Codex, Scope::Global);
        broken.why = Some("no\tframe".into());
        skills.set(None, vec![linked, broken]);
        assert_eq!(skills.listed[0].name, "a b");
        assert_eq!(skills.listed[0].description, "one line");
        assert_eq!(skills.listed[1].why.as_deref(), Some("no frame"));
        let rows = skills.rows();
        assert!(rows[0].linked && !rows[0].broken && !rows[1].linked && rows[1].broken);
    }

    #[test]
    fn the_section_shows_with_a_home_and_a_row_opens_its_file() {
        use crate::list::ListRow;
        use crate::model::{Action, Kind, Model, Origin, Section};
        let mut m = Model::default();
        let open = Action::ToggleSection { section: Section::Skills };
        m.update(open.clone());
        assert!(!m.sections().contains(&Section::Skills) && m.sidebar().is_none());
        let set = |listed| Action::SetSkills { on: true, dir: None, listed }.sent_by(Origin::System);
        m.update(set(vec![skill("b", Group::Codex, Scope::Global), skill("a", Group::Claude, Scope::Global)]));
        m.update(open.clone());
        assert_eq!(m.sidebar(), Some(Section::Skills));
        let global = ListRow::SkillGroup(Scope::Global);
        let rows = [global.clone(), ListRow::Skill("/Claude/a".into()), ListRow::Skill("/Codex/b".into())];
        assert_eq!(m.list_rows(), rows);
        // ↵ opens the row's SKILL.md in a viewer: the second skill's.
        m.update(Action::ListMove { delta: 1 });
        m.update(Action::ListChoose { axis: crate::Axis::Right });
        assert!(m.panes.iter().any(|p| matches!(&p.kind, Kind::File { path } if path == "/s/b/SKILL.md")));
        // Folding its heading hides its skills; the selection goes to the heading.
        m.update(open);
        m.update(Action::ListMove { delta: 1 });
        m.update(Action::SkillGroupFold { scope: Scope::Global });
        assert_eq!((m.list_rows(), m.list), (vec![global.clone()], Some(0)));
        m.update(Action::ListChoose { axis: crate::Axis::Right });
        assert_eq!(m.list_rows().len(), 3, "↵ on the heading unfolds it");
        // A workspace's fold is its own: another repository's group stays open.
        let ws = |dir: &str| Action::SetSkills {
            on: true,
            dir: Some(dir.into()),
            listed: vec![skill("w", Group::Claude, Scope::Workspace)],
        };
        m.update(ws("/app").sent_by(Origin::System));
        m.update(Action::SkillGroupFold { scope: Scope::Workspace });
        assert!(m.skills.is_folded(Scope::Workspace));
        m.update(ws("/lib").sent_by(Origin::System));
        assert!(!m.skills.is_folded(Scope::Workspace));
        m.update(ws("/app").sent_by(Origin::System));
        assert!(m.skills.is_folded(Scope::Workspace), "back in app: folded as left");
        // No home: the section closes.
        m.update(Action::SetSkills { on: false, dir: None, listed: Vec::new() }.sent_by(Origin::System));
        assert!(m.sidebar().is_none() && !m.sections().contains(&Section::Skills));
        // No listed checkout: no workspace folder.
        assert_eq!(m.workspace_folder(), None);
    }

    #[test]
    fn each_runner_loads_its_own_folders_and_the_box_says_whose_line_it_is() {
        use crate::model::{Action, Model};
        use crate::runner::RunnerId;
        let (claude, codex) = (Some(RunnerId::Claude), Some(RunnerId::Codex));
        assert!(loads(claude, Group::Claude) && loads(claude, Group::Plugins) && !loads(claude, Group::Agents));
        assert!(loads(codex, Group::Codex) && loads(codex, Group::Agents) && !loads(codex, Group::Claude));
        // A saved agent with no runner starts nothing: any skill.
        assert!(loads(None, Group::Codex));
        // Claude's `tidy`, Codex's `notes`, the shared `review`; read before the box ever opened.
        let skill = |name: &str, runner| crate::compose::SkillName { name: name.into(), runner };
        let skills = vec![skill("tidy", Group::Claude), skill("notes", Group::Codex), skill("review", Group::Agents)];
        let agents = vec!["claude".into(), "codex".into(), "bob".into()];
        let names = crate::compose::Names { agents, skills };
        let known = crate::compose::Known { names, ..Default::default() };
        let mut m = Model::default();
        // A saved agent's runner is its file's.
        let bob = crate::agents::Saved::new("bob".into(), Some("codex"), Some("gpt-6-astra"), "Be Bob.");
        m.update(Action::SetSavedAgents { saved: vec![bob], dir: None }.sent_by(crate::model::Origin::System));
        let file = |m: &mut Model, line: &str| {
            m.update(Action::TaskFromLine {
                line: line.into(),
                known: known.clone(),
                open: false,
                body: None,
                by: None,
            });
            let task = m.tasks.list.last().expect("filed");
            (task.title.clone(), task.skills.clone())
        };
        // A skill the line's runner does not load is no tag: it stays in the title.
        assert_eq!(file(&mut m, "fix @codex $tidy"), ("fix $tidy".into(), vec![]));
        assert_eq!(file(&mut m, "fix @codex $review"), ("fix".into(), vec!["review".into()]));
        assert_eq!(file(&mut m, "fix $tidy"), ("fix".into(), vec!["tidy".into()]), "no agent: the default's");
        assert_eq!(file(&mut m, "fix @bob $tidy $review"), ("fix $tidy".into(), vec!["review".into()]));
        // The box offers its runner's, at once when the line's agent changes.
        let names = Some(known.names.clone());
        m.update(Action::OpenCompose { text: "fix $".into() });
        m.update(Action::SetKnown { line: "fix $".into(), typing: None, names, paths: vec![], entries: vec![] });
        let offered =
            |m: &Model| m.dropdown().map(|menu| menu.rows.into_iter().map(|row| row.name).collect::<Vec<_>>());
        assert_eq!(offered(&m), Some(vec!["tidy".to_string()]));
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Replace { range: None, text: "fix @codex $".into() } });
        assert_eq!((m.compose_runner(), offered(&m)), (codex, Some(vec!["notes".to_string(), "review".to_string()])));
        // `@`'s row says what a saved agent starts.
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Replace { range: None, text: "fix @bo".into() } });
        let detail = m.dropdown().and_then(|menu| menu.rows.into_iter().next()).map(|row| row.detail);
        assert_eq!(detail.as_deref(), Some("saved agent · codex gpt-6-astra"));
    }

    #[test]
    fn the_cursor_stays_on_a_linked_skill_through_a_read() {
        use crate::model::{Action, Model, Origin, Section};
        // One file, listed under Agents and, through a link, under Claude.
        let shared = skill("shared", Group::Agents, Scope::Global);
        let linked = Skill { source: Some("/s/shared".into()), ..skill("shared", Group::Claude, Scope::Global) };
        let set = || Action::SetSkills { on: true, dir: None, listed: vec![linked.clone(), shared.clone()] };
        let mut m = Model::default();
        m.update(set().sent_by(Origin::System));
        m.update(Action::ToggleSection { section: Section::Skills });
        m.update(Action::ListMove { delta: 1 });
        assert_eq!(m.list, Some(2));
        m.update(set().sent_by(Origin::System));
        assert_eq!(m.list, Some(2), "still on Claude's row");
    }
}
