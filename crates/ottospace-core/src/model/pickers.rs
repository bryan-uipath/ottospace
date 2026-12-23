//! The new-task box's pickers, in its field's bottom edge: project (`#`), repository (`>`), machine
//! (`%`, once a worker is paired) and agent (`@`), each showing what ↵ will use. A click, or Tab and ⇧Tab, opens one's list; taking a
//! row is the picker's choice (`Picked`), kept off the line, so the line is only what is asked (typed
//! or spoken). A tag typed in the line still wins over its picker's; taking a row takes it out.
//! ⌥↵ on an agent makes it the default (`default_agent`), the user's act alone. The effort's (`!`)
//! shows beside the agent's while its runner and model take effort levels: `@claude@high` in the line.
//! Then the permission mode's (`?`), while its runner takes one: never typed, the user's alone.

use serde::Serialize;

use super::{Effect, Model};
use crate::agents;
use crate::complete::{self, Dropdown, Row};
use crate::compose;
use crate::later::{CLOCKS, Clock};
use crate::runner::RunnerId;

/// Why a client's ⌥↵ in the agent list is refused: it writes the user's settings.
pub const DEFAULT_USERS: &str = "only the user sets the default agent";

/// What the pickers show: the project (none: untagged), where ↵ starts the agent (`app · main`, a
/// folder; none: the home folder), and the agent, `default` when it is `default_agent`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choices {
    pub project: Option<String>,
    pub place: Option<String>,
    /// The machine's picker, while a worker is paired: its name, else `this Mac`.
    pub machine: Option<String>,
    pub agent: String,
    pub default: bool,
    /// The effort's picker, while it shows: `high effort`, `effort` (the CLI's own).
    pub effort: Option<String>,
    /// The permission mode's picker, while it shows: `plan`, `mode` (the CLI's own).
    pub permission: Option<String>,
    /// The clock's words: `now`, `at 22:00`. None: this instance keeps no `later.json` (another
    /// one read it).
    pub when: Option<String>,
}

/// The kind of a list's first row, the one that takes the choice back.
pub(super) const NONE: &str = "none";

/// The machine picker's first row.
const HERE: &str = "this Mac";

impl Model {
    /// The pickers the open box shows, in Tab's order. The quick note's is its project's alone.
    pub fn compose_pickers(&self) -> Vec<char> {
        if self.compose.is_none() {
            return Vec::new();
        }
        if self.quick.is_some() {
            return vec!['#'];
        }
        // A machine once one is paired, and not for a routine's or an agent's line: their files are written here.
        // One picked and removed since still shows, to pick another.
        let machine = self.box_machines() || self.compose_picked.machine.is_some();
        let shown = |mark: &char| match mark {
            '%' => machine,
            // An agent's file is written in the agents folder: no repository to pick (`agent_draft`).
            '>' => self.compose_agent.is_none(),
            '!' => !self.compose_efforts().is_empty(),
            '?' => self.compose_modes(),
            // A time only where it can be kept: this instance holds later.json.
            '~' => self.later.read,
            _ => true,
        };
        ['#', '>', '%', '@', '!', '?', '~'].into_iter().filter(shown).collect()
    }

    /// The box's agent starts in a permission mode the user can pick. A worker's task: its `Start` carries none.
    fn compose_modes(&self) -> bool {
        let runner = self.compose_plan().filter(|_| !self.box_sends()).and_then(|plan| self.agent(&plan.agent).runner);
        runner.is_some_and(|runner| runner.spec().terminal.mode_flag.is_some())
    }

    /// The effort levels the box's agent takes (`Models::levels`): none, no effort picker.
    pub(super) fn compose_efforts(&self) -> Vec<String> {
        let Some(plan) = self.compose_plan() else { return Vec::new() };
        let (default, models, saved) = (self.default_agent(), &self.models, &self.saved_agents);
        let launch = agents::launch(Some(&plan.agent), default, models, saved, String::new());
        launch.map(|launch| models.levels(launch.runner, launch.model.as_deref())).unwrap_or_default()
    }

    /// The level the box's task would start at: the line's or picked, its saved agent's, the worker's.
    fn compose_effort(&self, draft: &compose::Draft, agent: &str) -> Option<String> {
        let (default, effort) = (self.default_agent(), self.default_effort.as_deref());
        agents::effort(agent, draft.effort.as_deref(), default, effort, &self.models, &self.saved_agents)
    }

    /// What the pickers show, while the box has them.
    pub fn compose_choices(&self) -> Option<Choices> {
        if self.quick.is_some() {
            return None;
        }
        let draft = self.compose_draft()?;
        let plan = self.compose_plan()?;
        let place = plan.dir.map(|dir| match plan.branch {
            Some(branch) => format!("{dir} · {branch}"),
            None => dir,
        });
        let default = plan.agent.eq_ignore_ascii_case(self.default_agent());
        let when = self.compose_pickers().contains(&'~').then(|| self.compose_picked.when.label(self.now, &self.zone));
        let effort = self.compose_pickers().contains(&'!').then(|| match self.compose_effort(&draft, &plan.agent) {
            Some(level) => format!("{level} effort"),
            None => "effort".into(),
        });
        let machine = draft.machine.clone().unwrap_or_else(|| HERE.to_string());
        let machine = self.compose_pickers().contains(&'%').then_some(machine);
        let permission = self.compose_pickers().contains(&'?').then(|| match self.compose_picked.permission {
            Some(mode) => mode.label().into(),
            None => "mode".into(),
        });
        let (project, agent) = (draft.project, plan.agent);
        Some(Choices { project, place, machine, agent, default, effort, permission, when })
    }

    /// The box offers a project dropdown once some task has a project (a typed new one alone is none).
    pub fn compose_offers_project(&self) -> bool {
        !self.candidates('#').is_empty()
    }

    /// The name a picker's list has highlighted at first: the line's own (`""` for its none row).
    fn picker_current(&self, mark: char) -> String {
        let draft = self.compose_draft();
        let draft = draft.as_ref();
        match mark {
            '#' if self.quick.is_some() => self.quick_project(),
            '#' => draft.and_then(|draft| draft.project.clone()),
            '>' => draft.and_then(|draft| draft.repo.clone()),
            '%' => draft.and_then(|draft| draft.machine.clone()),
            // None picked or typed is the none row.
            '!' => draft.and_then(|draft| draft.effort.clone()),
            '?' => self.compose_picked.permission.map(|mode| mode.label().into()),
            // Now is the none row.
            '~' => Some(self.compose_picked.when).filter(|when| *when != Clock::Now).map(|when| when.name().into()),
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
            '%' => std::iter::once(none(HERE)).chain(named("machine")).collect(),
            // On a worker: its folders alone, always one.
            '>' if self.compose_draft().is_some_and(|draft| self.box_machine(&draft).is_some()) => {
                named("repo").collect()
            }
            // Repositories, not their worktrees (the box's worktree choice is its own); a worktree
            // the line names is still the one chosen.
            '>' => {
                let home = self.home.as_deref();
                let repos = self.repos.iter().map(|r| row("repo", r.name.clone(), super::short(home, &r.path)));
                let mut rows: Vec<Row> = std::iter::once(none("no repository")).chain(repos).collect();
                let typed = self.picker_current('>');
                if !typed.is_empty() && !rows.iter().any(|row| row.name.eq_ignore_ascii_case(&typed)) {
                    rows.push(row("repo", typed, "worktree".into()));
                }
                rows
            }
            // Its own first (the saved agent's or the worker's, or the CLI's), then each level.
            '!' => {
                let draft = self.compose_draft().unwrap_or_default();
                let agent = self.compose_plan().map(|plan| plan.agent).unwrap_or_default();
                let own = self.compose_effort(&compose::Draft { effort: None, ..draft }, &agent);
                let own = own.map_or_else(|| "default effort".into(), |level| format!("default · {level}"));
                let levels = self.compose_efforts().into_iter().map(|level| row("effort", level, String::new()));
                std::iter::once(none(&own)).chain(levels).collect()
            }
            '?' => {
                let modes = agents::Permission::ALL.map(|mode| row("mode", mode.label().into(), String::new()));
                std::iter::once(none("default mode")).chain(modes).collect()
            }
            // Now, then each time still ahead with its local time.
            '~' => {
                let (now, zone) = (self.now, self.zone);
                let at = |clock: Clock| clock.at(now, &zone).map(|at| crate::calendar::clock(at, zone.at(at)));
                let times = CLOCKS.into_iter().filter_map(|clock| Some(row("time", clock.name().into(), at(clock)?)));
                std::iter::once(none(Clock::Now.name())).chain(times).collect()
            }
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
                // Personas first: the default, then the saved agents, then each runner and its models.
                let saved = |name: &String| self.is_saved(name);
                names.sort_by_key(|name| (!name.eq_ignore_ascii_case(default), !saved(name)));
                // The default is the worker, unless a saved agent is the default.
                let worker = if self.is_saved(default) { "default" } else { "worker · default" };
                let detail = |name: &str| match name.eq_ignore_ascii_case(default) {
                    true => worker.into(),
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
        // A saved agent too, once its file names a runner: a default must start something.
        let built_in = RunnerId::named(name).is_some() || agents::typed(name).is_some();
        if built_in {
            return Some(name.clone());
        }
        // In small letters, as the settings take it: `Bob.md` is the default `bob`.
        let saved = self.is_saved(name) && self.agent(name).runner.is_some();
        Some(name.to_ascii_lowercase()).filter(|name| saved && agents::default_name(name))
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
