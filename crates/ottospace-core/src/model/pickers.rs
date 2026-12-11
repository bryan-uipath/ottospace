//! The new-task box's pickers, in its field's bottom edge: project (`#`), repository (`>`) and
//! agent (`@`), each showing what ↵ will use. A click, or Tab and ⇧Tab, opens one's list; taking a
//! row is the picker's choice (`Picked`), kept off the line, so the line is only what is asked (typed
//! or spoken). A tag typed in the line still wins over its picker's; taking a row takes it out.
//! ⌥↵ on an agent makes it the default (`default_agent`), the user's act alone.

use serde::Serialize;

use super::{Effect, Model};
use crate::agents;
use crate::complete::{self, Dropdown, Row};
use crate::compose;
use crate::runner::RunnerId;

/// Why a client's ⌥↵ in the agent list is refused: it writes the user's settings.
pub const DEFAULT_USERS: &str = "only the user sets the default agent";

/// What the pickers show: the project (none: untagged), where ↵ starts the agent (`app · main`, a
/// folder; none: the home folder), and the agent, `default` when it is `default_agent`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choices {
    pub project: Option<String>,
    pub place: Option<String>,
    pub agent: String,
    pub default: bool,
}

/// The kind of a list's first row, the one that takes the choice back.
pub(super) const NONE: &str = "none";

/// The open box's choices as rows of options to click (design C, `docs/ai/web-new-task.md`):
/// WHERE (`>`), WHO (`@`), and PROJECT (`#`) while some task has one. A click is `ComposePick`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Readout {
    pub rows: Vec<ReadRow>,
}

/// One row: its picker's mark, the options shown, and whether its list (`more ▾`) has others.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReadRow {
    pub mark: char,
    pub options: Vec<ReadOption>,
    pub more: bool,
}

/// An option: a name, or `None` for "no repository" / "no project". `lit`: ↵ uses it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReadOption {
    pub name: Option<String>,
    pub lit: bool,
}

/// How many named options a row shows; the rest are in its list.
pub const READ_SHOWN: usize = 4;

impl Model {
    /// The pickers the open box shows, in Tab's order. The quick note's is its project's alone.
    pub fn compose_pickers(&self) -> &'static [char] {
        match (&self.compose, &self.quick) {
            (None, _) => &[],
            (Some(_), Some(_)) => &['#'],
            (Some(_), None) => &['#', '>', '@'],
        }
    }

    /// What the pickers show, while the box has them.
    pub fn compose_choices(&self) -> Option<Choices> {
        if self.compose_pickers().len() < 3 {
            return None;
        }
        let draft = self.compose_draft()?;
        let plan = self.compose_plan()?;
        let place = plan.dir.map(|dir| match plan.branch {
            Some(branch) => format!("{dir} · {branch}"),
            None => dir,
        });
        let default = plan.agent.eq_ignore_ascii_case(self.default_agent());
        Some(Choices { project: draft.project, place, agent: plan.agent, default })
    }

    /// The open box's rows of options, while it has its three pickers (not the quick note's).
    pub fn compose_readout(&self) -> Option<Readout> {
        if self.compose_pickers().len() < 3 {
            return None;
        }
        let draft = self.compose_draft()?;
        let plan = self.compose_plan()?;
        // WHERE lights the repository ↵ starts in; none at all: the home folder. A folder from
        // the dropdown, a routine's, or the workspace's that no listed repository holds: nothing lit.
        let where_lit = match (self.compose_folder(), self.compose_routine) {
            (None, false) => self.starts_in(draft.repo.as_deref()),
            _ => None,
        };
        // Each list's names, as `more ▾` opens it (its none row left out).
        let listed = |mark| -> Vec<String> {
            self.picker_rows(mark).into_iter().filter(|row| row.kind != NONE).map(|row| row.name).collect()
        };
        let mut rows = vec![row('>', self.compose_picks().wheres, &listed('>'), where_lit, true)];
        let whos = listed('@');
        let lit = whos.iter().find(|name| name.eq_ignore_ascii_case(&plan.agent)).cloned();
        rows.push(row('@', whos.clone(), &whos, Some(lit), false));
        // PROJECT only once some task has a project (a typed new one alone is no row).
        if !self.candidates('#').is_empty() {
            let projects = listed('#');
            rows.push(row('#', projects.clone(), &projects, Some(draft.project), true));
        }
        Some(Readout { rows })
    }

    /// The listed repository ↵ would start in, by its name (a worktree's gives its repository's):
    /// the line's or picker's, else the workspace's checkout's. `Some(None)`: the home folder;
    /// `None`: a folder no listed repository holds.
    fn starts_in(&self, named: Option<&str>) -> Option<Option<String>> {
        let path = match (named.and_then(|name| self.repo_named(name)), self.box_shared_place()) {
            (Some(path), _) | (None, (Some(path), _)) => path,
            (None, (None, Some(_))) => return None,
            (None, (None, None)) => return Some(None),
        };
        let owner = self.repos.iter().find(|repo| super::worktrees::paths(repo).any(|at| at == path))?;
        Some(Some(owner.name.clone()))
    }

    /// The name a picker's list has highlighted at first: the line's own (`""` for its none row).
    fn picker_current(&self, mark: char) -> String {
        let draft = self.compose_draft();
        let draft = draft.as_ref();
        match mark {
            '#' if self.quick.is_some() => self.quick_project(),
            '#' => draft.and_then(|draft| draft.project.clone()),
            '>' => draft.and_then(|draft| draft.repo.clone()),
            _ => Some(draft.and_then(|draft| draft.agent.clone()).unwrap_or_else(|| self.default_agent().into())),
        }
        .unwrap_or_default()
    }

    /// A picker's rows: for a project or a repository first "none", which takes the choice back; the
    /// agent's default first, then each runner and its models, then the saved agents.
    pub(super) fn picker_rows(&self, mark: char) -> Vec<Row> {
        let row = |kind: &'static str, name: String, detail: String| Row { name, kind, detail, matched: Vec::new() };
        let none = |name: &str| row(NONE, name.into(), String::new());
        let named = |kind| self.candidates(mark).into_iter().map(move |c| row(kind, c.name, c.detail));
        match mark {
            '#' => {
                let mut rows: Vec<Row> = std::iter::once(none("no project")).chain(named("project")).collect();
                // A project typed that no task has yet: still the one chosen.
                let typed = self.picker_current('#');
                if !typed.is_empty() && !rows.iter().any(|row| row.name == typed) {
                    rows.push(row("project", typed, "new".into()));
                }
                rows
            }
            '>' => std::iter::once(none("no repository")).chain(named("repo")).collect(),
            '@' => {
                let mut names = self.compose_picks().whos;
                // The saved agents, and a model typed that no list has: still the one chosen.
                let typed = self.picker_current('@');
                for name in self.known.names.agents.iter().chain([&typed]) {
                    if !names.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
                        names.push(name.clone());
                    }
                }
                // Only a name that reads back as the tag (no space in it).
                names.retain(|name| compose::taggable('@', name));
                let default = self.default_agent();
                let detail = |name: &str| match name.eq_ignore_ascii_case(default) {
                    true => "default".into(),
                    false => self.agent_kind(name),
                };
                names.into_iter().map(|name| row("agent", name.clone(), detail(&name))).collect()
            }
            _ => Vec::new(),
        }
    }

    /// The open picker's list: its rows, the one highlighted (that ↑ ↓ went to, else the line's
    /// own). `None`: no picker is open, or the line does not have the keyboard.
    pub fn picker_menu(&self) -> Option<Dropdown> {
        // Only a picker the box shows: the quick note has none.
        let (mark, moved) = self
            .compose_picker
            .as_ref()
            .filter(|(mark, _)| self.composing() && self.compose_pickers().contains(mark))?;
        let rows = self.picker_rows(*mark);
        let current = self.picker_current(*mark);
        // The row moved to by its exact name (`Foo` and `foo` are two projects); the line's own by
        // its name, then whatever its case.
        let exact = |name: &str| rows.iter().position(|row| row.name == name && row.kind != NONE);
        let alike = |name: &str| rows.iter().position(|row| row.name.eq_ignore_ascii_case(name) && row.kind != NONE);
        let none = rows.iter().position(|row| row.kind == NONE);
        let mine = if current.is_empty() { none } else { exact(&current).or_else(|| alike(&current)) };
        let moved = moved.as_deref().map(|name| if name.is_empty() { none } else { exact(name) });
        let selected = moved.flatten().or(mine).or((!rows.is_empty()).then_some(0));
        Some(Dropdown { mark: *mark, typed: String::new(), start: 0, rows, selected, note: None, stale: false })
    }

    /// A click on a picker: its list opens, or closes if it is the one open. `None` closes any.
    pub(super) fn picker_toggle(&mut self, mark: Option<char>) {
        let open = self.compose_picker.as_ref().map(|(open, _)| *open);
        self.compose_picker = match mark {
            Some(mark) if self.composing() && self.compose_pickers().contains(&mark) && open != Some(mark) => {
                Some((mark, None))
            }
            _ => None,
        };
    }

    /// Tab (`delta` 1) or ⇧Tab (-1) with no tag to finish: the next picker's list, and after the
    /// last none (back to typing). One step, whatever the size of `delta`.
    pub(super) fn picker_step(&mut self, delta: i32) {
        let order = self.compose_pickers();
        if !self.composing() || order.is_empty() {
            return;
        }
        let at = self.compose_picker.as_ref().and_then(|(open, _)| order.iter().position(|mark| mark == open));
        // Positions 0..len are the pickers, len is the line.
        let len = order.len() as i32 + 1;
        let from = at.map_or(len - 1, |at| at as i32);
        let to = (from + delta.signum()).rem_euclid(len) as usize;
        self.compose_picker = order.get(to).map(|mark| (*mark, None));
    }

    /// ↑ or ↓ in the open list.
    pub(super) fn picker_move(&mut self, delta: i32) {
        let Some(menu) = self.picker_menu() else { return };
        let to = complete::moved(menu.selected, delta, menu.rows.len());
        // The none row by no name: a project may be called "no project".
        let name = to
            .and_then(|at| menu.rows.get(at))
            .map(|row| if row.kind == NONE { String::new() } else { row.name.clone() });
        if let Some((_, moved)) = &mut self.compose_picker {
            *moved = name;
        }
    }

    /// Row `index` of the open list taken: its tag in the line (none: out of it); the list closes.
    pub(super) fn picker_take(&mut self, index: usize) {
        let Some(menu) = self.picker_menu() else { return };
        let Some(row) = menu.rows.get(index) else { return };
        let name = (row.kind != NONE).then(|| row.name.clone());
        self.compose_pick(menu.mark, name);
    }

    /// Whether ⌥↵ would make the agent highlighted in the open list the default: a runner, or a
    /// runner and a model (a saved agent is never `default_agent`). Its name.
    pub fn picker_default(&self) -> Option<String> {
        let menu = self.picker_menu().filter(|menu| menu.mark == '@')?;
        let name = &menu.rows.get(menu.selected?)?.name;
        let built_in = RunnerId::named(name).is_some() || agents::typed(name).is_some();
        built_in.then(|| name.clone())
    }

    /// ⌥↵ in the agent list: the highlighted agent becomes `default_agent`, written to the settings
    /// as the user's own act. The choice, and the line's `@agent`, go: the default needs none.
    pub(super) fn picker_make_default(&mut self, effects: &mut Vec<Effect>) {
        let Some(agent) = self.picker_default().filter(|_| self.by_user) else { return };
        self.compose_picker = None;
        self.compose_pick('@', None);
        if !self.default_agent().eq_ignore_ascii_case(&agent) {
            self.default_agent = Some(agent.clone());
            effects.push(Effect::SaveDefaultAgent { agent });
        }
    }
}

/// A row of `names`: the first `READ_SHOWN`, each name once, the lit one always among them (in the
/// last's place), then the none option where the row has one; `more` while `listed` has a name not
/// shown. `lit`: `None`, nothing lit; `Some(None)`, the none.
fn row(mark: char, names: Vec<String>, listed: &[String], lit: Option<Option<String>>, none: bool) -> ReadRow {
    // By name, once: a click picks by name, so two repositories of one name are one option.
    let mut shown: Vec<String> = Vec::new();
    for name in names {
        if shown.len() < READ_SHOWN && !shown.iter().any(|seen| seen.eq_ignore_ascii_case(&name)) {
            shown.push(name);
        }
    }
    if let Some(Some(name)) = &lit
        && !shown.iter().any(|shown| shown.eq_ignore_ascii_case(name))
    {
        shown.truncate(READ_SHOWN - 1);
        shown.push(name.clone());
    }
    let is_lit = |name: Option<&String>| match (&lit, name) {
        (Some(Some(lit)), Some(name)) => lit.eq_ignore_ascii_case(name),
        (Some(None), None) => true,
        _ => false,
    };
    let mut options: Vec<ReadOption> =
        shown.iter().map(|name| ReadOption { name: Some(name.clone()), lit: is_lit(Some(name)) }).collect();
    if none {
        options.push(ReadOption { name: None, lit: is_lit(None) });
    }
    let more = listed.iter().any(|name| !shown.iter().any(|seen| seen.eq_ignore_ascii_case(name)));
    ReadRow { mark, options, more }
}
