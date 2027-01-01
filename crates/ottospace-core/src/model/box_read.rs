//! What the new-task box's line says, read once. Each question about the box (where it goes, who runs it, what its
//! pickers show) starts from the line, and a draw asks dozens: `Model::box_read` reads the line, and the answers
//! others start from are kept while it lives. It borrows the model, so nothing it read from can change under it.

use std::cell::OnceCell;
use std::ops::Deref;

use super::call_box::BoxCall;
use super::pickers::{Attached, Badge, Choices, GLOBAL, HERE, NAME, Shown};
use super::rounds::and;
use super::worktrees::{NewWorktree, WorktreeChoice, paths};
use super::*;
use crate::agents::Permission;
use crate::later::Clock;
use crate::workers::Access;

pub struct BoxRead<'a> {
    model: &'a Model,
    /// What the line alone says.
    line: Option<Draft>,
    /// With the pickers' choices: `Model::compose_draft`.
    pub(super) draft: Option<Draft>,
    plan: OnceCell<Option<Plan>>,
    pickers: OnceCell<Vec<char>>,
    worktree: OnceCell<Option<NewWorktree>>,
}

/// What the line does not change is the model's.
impl Deref for BoxRead<'_> {
    type Target = Model;

    fn deref(&self) -> &Model {
        self.model
    }
}

impl Model {
    /// The box's line, read now, for more than one question of it.
    pub fn box_read(&self) -> BoxRead<'_> {
        let line = self.compose_line().map(|line| self.draft(line));
        let draft = line.clone().map(|mut draft| {
            self.with_picks(&mut draft);
            draft
        });
        let (plan, pickers, worktree) = Default::default();
        BoxRead { model: self, line, draft, plan, pickers, worktree }
    }
}

impl<'a> BoxRead<'a> {
    pub(super) fn compose_plan(&self) -> Option<Plan> {
        self.plan.get_or_init(|| self.plan_now()).clone()
    }

    fn plan_now(&self) -> Option<Plan> {
        let draft = self.draft.clone()?;
        let default = self.default_agent();
        // A new app: its builder, whoever the default is, and no task; in the repository named, else the user's own apps.
        if self.compose_applet {
            let agent = draft.agent.unwrap_or_else(|| crate::applets::BUILDS.into());
            return Some(Plan { agent, starts: false, dir: draft.repo, branch: None });
        }
        let agent = draft.agent.clone().unwrap_or_else(|| default.to_string());
        // The quick note box's ↵ files it: nothing starts.
        let starts = self.quick.is_none() && self.launches(&agent);
        // On a worker: the folder it shares, by name.
        if draft.machine.is_some() {
            return Some(Plan { agent, starts, dir: draft.repo, branch: None });
        }
        if let Some(folder) = self.compose_folder() {
            return Some(Plan { agent, starts, dir: Some(folder.to_string()), branch: None });
        }
        let path = draft.repo.as_deref().and_then(|name| self.repo_named(name));
        // A routine's line names no repository: it is written in the routines folder (`routine_draft`).
        if self.compose_routine && path.is_none() {
            return Some(Plan { agent, starts, dir: self.routines.dir.clone(), branch: None });
        }
        // An agent's line too: it is written in the agents folder (`agent_draft`).
        if self.compose_agent.is_some() {
            return Some(Plan { agent, starts, dir: self.agents_dir.clone(), branch: None });
        }
        // None on the line: the folder of the workspace it would join.
        let (repo, folder) = if path.is_none() { self.box_shared_place() } else { (None, None) };
        if let Some(folder) = folder {
            return Some(Plan { agent, starts, dir: Some(folder), branch: None });
        }
        let path = path.or(repo);
        let checkouts = self.repos.iter().flat_map(|repo| {
            let worktrees = repo.worktrees.iter().map(|w| (&w.path, &w.name, &w.branch));
            std::iter::once((&repo.path, &repo.name, &repo.branch)).chain(worktrees)
        });
        let found = path.and_then(|path| checkouts.into_iter().find(|(at, ..)| **at == path));
        let (dir, branch) = found.map_or((None, None), |(_, name, branch)| (Some(name.clone()), branch.clone()));
        Some(Plan { agent, starts, dir, branch })
    }

    pub(super) fn compose_status(&self) -> Option<String> {
        let plan = self.compose_plan()?;
        // A draft's "Discard?": Esc again discards it (`capture_model`), ↵ keeps it; a list's row first.
        if self.capture.as_ref().is_some_and(|draft| draft.asked) && self.enter() == Enter::Add {
            return Some("Esc again discards the capture · ↵ keeps it".into());
        }
        // A picker's list: ↵ takes its row; in the agent's, ⌥↵ makes it the default.
        if let Some(menu) = self.picker_menu() {
            let row = menu.selected.and_then(|at| menu.rows.get(at));
            // By name alone, as the picker shows it: the marks are the line's.
            let name = row.map_or("", |row| row.name.as_str());
            match menu.mark {
                pickers::ATTACHED_MENU => return Some("↵ removes it · Esc closes the list".into()),
                pickers::MORE_MENU => return Some("↵ opens it · Esc closes the list".into()),
                _ if row.is_some_and(|row| row.kind == pickers::BACK) => {
                    return Some("↵ lists the repositories · Esc closes the list".into());
                }
                pickers::ADD_MENU => return Some("↵ takes it · Esc closes the list".into()),
                _ => {}
            }
            let default = if self.picker_default().is_some() { " · ⌥↵ makes it the default" } else { "" };
            return Some(format!("↵ takes {name}{default} · Esc closes the list"));
        }
        if let Some(menu) = self.dropdown() {
            match self.enter() {
                Enter::Wait => return Some("↵ waits for the list · Esc closes it".into()),
                Enter::Take(row) => {
                    let name = menu.rows.get(row).map_or("", |row| row.name.as_str());
                    let name = if menu.mark == '/' { name.to_string() } else { format!("{}{name}", menu.mark) };
                    let does = match self.taking(row) {
                        Some(_) => format!("↵ takes {name}"),
                        None => format!("↵: no room in the line for {name}"),
                    };
                    return Some(format!("{does} · Esc closes the list"));
                }
                Enter::Add => {}
            }
        }
        if self.compose_applet {
            let editor = if self.compose_modal() { " · ⌃G editor" } else { "" };
            return Some(format!("↵ make it{editor} · Esc"));
        }
        // A time on the clock: ↵ files it for then.
        if let Some(when) = self.compose_choices().and_then(|c| c.when).filter(|when| when != "now") {
            return Some(format!("↵ files it · {when} · Esc"));
        }
        // Terse: the pickers above it say who, where and on which branch.
        if self.quick.is_some() {
            let place = match self.compose_worktree() {
                Some(choice) if choice.new => {
                    let on = if choice.there { format!(" on {}", choice.branch) } else { String::new() };
                    format!(" in a new worktree of {}{on}", choice.repo)
                }
                Some(_) if self.compose_joined().is_some() && !self.compose_elsewhere() => BINDS_TOO.into(),
                Some(choice) => format!(" in {}", choice.repo),
                None => String::new(),
            };
            return Some(format!("↵ file for later · ⌘↵ start now{place} · Esc"));
        }
        if !plan.starts {
            return Some("↵ file; nothing starts · Esc".into());
        }
        // A workspace with something in it is about to be the task's: said, whatever else is.
        // Not "this workspace" while the box goes to another: its pinned line names that one.
        // Where the box offers the choice, always one or the other: it is what differs.
        let takes = match self.compose_where() {
            Some(_) if self.compose_joined().is_none() => OWN_TOO,
            Some(_) if !self.compose_elsewhere() => BINDS_TOO,
            _ => "",
        };
        // ⌃G only where it edits this line.
        let editor = if self.compose_modal() { " · ⌃G editor" } else { "" };
        // No room here (`box_waits`): it waits, in a workspace of its own, or starts on the machine offered.
        let does = match self.waits() {
            Some(waits) => {
                let there = waits.on.map(|name| format!(" · ⌃↵ start on {name}")).unwrap_or_default();
                format!("↵ wait in line{there} · ⌘↵ start now")
            }
            None => format!("↵ start{takes}"),
        };
        Some(format!("{does} · ⌘⇧↵ later{editor} · Esc"))
    }

    pub(super) fn compose_repo(&self) -> Option<String> {
        self.draft.as_ref()?.repo.as_ref().and_then(|name| self.repo_named(name))
    }

    /// Where a new routine's task works, as filed (`Task::dir`): the folder taken, else the repository. Its scope.
    pub(super) fn routine_dir(&self) -> Option<String> {
        self.compose_taken().map(|taken| taken.place.clone()).or_else(|| self.compose_repo())
    }

    fn compose_folder(&self) -> Option<&'a str> {
        self.compose_taken().map(|taken| taken.typed.as_str())
    }

    pub(super) fn compose_taken(&self) -> Option<&'a Taken> {
        let taken = self.model.taken_named().filter(|_| !self.compose_applet)?;
        (!compose::relative(&taken.typed) || self.compose_repo() == taken.repo).then_some(taken)
    }

    pub fn compose_joined(&self) -> Option<Owner> {
        // A quick note with no choice to show gets its own; so does a worker's task: this workspace's
        // folder is not where it runs.
        let own = self.box_sends() || self.quick.is_some() && self.compose_where().is_none();
        self.joins().filter(|_| !own && !(self.box_makes() && self.compose_where().is_some()))
    }

    pub(super) fn compose_where(&self) -> Option<&'static str> {
        // On a worker it runs in the folder shared there. A new app opens beside what is on show.
        if self.box_sends() || self.compose_applet {
            return None;
        }
        if let Some(choice) = self.compose_worktree() {
            return Some(if choice.new { "new worktree" } else { "this checkout" });
        }
        let of = self.joins()?;
        let now = self.compose_picked.when == crate::later::Clock::Now;
        let starts = now && self.compose_plan().is_some_and(|plan| plan.starts);
        // ⌘T's workspace holds one `Kind::Empty` pane: still empty.
        let filled = |id: &PaneId| self.pane(*id).is_some_and(|pane| pane.kind != Kind::Empty);
        let mut tabs = self.tabs.iter().zip(self.tab_panes());
        let holds =
            !self.members(&of).is_empty() || tabs.any(|(tab, panes)| tab.space == of && panes.iter().any(filled));
        (starts && holds).then_some(if self.compose_worktree { "new workspace" } else { "this workspace" })
    }

    pub(super) fn box_worktree(&self) -> Option<NewWorktree> {
        self.worktree.get_or_init(|| self.worktree_now()).clone()
    }

    fn worktree_now(&self) -> Option<NewWorktree> {
        let root = self.repo_dirs.worktrees.clone()?;
        // A routine's or agent's line is written in its folder: no worktree (`routine_draft`, `agent_draft`).
        // Nor on a worker: it runs in the folder shared there.
        if self.box_sends() || self.compose_folder().is_some() || !self.box_tasks() {
            return None;
        }
        let draft = self.draft.as_ref()?;
        // The quick note's too: its ⌘↵ starts it.
        let starts =
            self.compose_plan().is_some_and(|plan| plan.starts || self.quick.is_some() && self.launches(&plan.agent));
        let named = draft.repo.as_deref().and_then(|name| self.repo_named(name));
        let place = match named {
            Some(path) => path,
            None => match self.box_shared_place() {
                (Some(repo), None) => repo,
                _ => return None,
            },
        };
        let repo = self.repos.iter().find(|repo| paths(repo).any(|path| path == place)).filter(|_| starts)?;
        let picked = self.box_branch().map(String::from);
        let there = picked.is_some();
        let branch = picked.unwrap_or_else(|| self.free_pair(&repo.path, &root, self.compose_seed, &[], ""));
        Some(NewWorktree { repo: repo.path.clone(), branch, root, seed: self.compose_seed, there })
    }

    pub(super) fn box_branch(&self) -> Option<&'a str> {
        let picked = self.model.compose_picked.branch.as_deref().filter(|_| !self.compose_worktree)?;
        let gone = self.compose_picked.repo.as_deref().is_none_or(|repo| !self.repo_listed(repo));
        if gone || self.compose_folder().is_some() {
            return None;
        }
        self.line.as_ref().is_some_and(|line| line.repo.is_none()).then_some(picked)
    }

    pub(super) fn box_makes(&self) -> bool {
        self.compose_worktree || self.box_branch().is_some()
    }

    pub(super) fn compose_worktree(&self) -> Option<WorktreeChoice> {
        let NewWorktree { repo, branch, there, .. } = self.box_worktree()?;
        let repo = self.repos.iter().find(|r| r.path == repo).map_or(repo, |r| r.name.clone());
        Some(WorktreeChoice { new: self.box_makes(), repo, branch, there })
    }

    pub(super) fn box_sends(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| draft.machine.is_some())
    }

    pub fn compose_call(&self) -> Option<BoxCall> {
        let draft = self.draft.as_ref().filter(|draft| self.box_calls(draft) && !self.compose_theirs)?;
        let names: Vec<&str> = draft.agents.iter().map(|(name, _)| name.as_str()).collect();
        let mediator = draft.agent.as_deref().unwrap_or(self.default_agent());
        let agents = names.len() + 1;
        let sees = if draft.shared { "; they see each other's terminals and pages" } else { "" };
        let shared = if draft.shared { " · shared" } else { "" };
        let builds = if self.low_disk() { " · no builds" } else { "" };
        let plans = self.compose_picked.permission == Some(Permission::Plan) && self.takes_mode(mediator);
        let does = if plans { "plans the change for you to approve, then makes it" } else { "makes the change" };
        Some(BoxCall {
            steps: [
                ("1 Apart", format!("{} each answer alone, in their own worktree{sees}", and(&names))),
                ("2 Answer", format!("{mediator} {does} and gives you one answer")),
            ],
            cost: format!(
                "{agents} agents · up to {agents} turns, not 1{shared}{builds}{}",
                self.call_mode(&names, mediator)
            ),
        })
    }

    pub(super) fn compose_pickers(&self) -> Vec<char> {
        self.pickers.get_or_init(|| self.pickers_now()).clone()
    }

    fn pickers_now(&self) -> Vec<char> {
        if self.compose.is_none() {
            return Vec::new();
        }
        if self.compose_applet {
            return vec![NAME, '>', '@'];
        }
        // An agent's file is written in the agents folder: its name, and the choice of its workspace.
        let place = self.compose_agent.is_none() || self.compose_where().is_some();
        // A time only where it can be kept: this instance holds later.json.
        let timed = self.later.read && self.quick.is_none();
        let shown = [
            (NAME, self.box_names()),
            ('>', place),
            ('@', true),
            ('!', !self.compose_efforts().is_empty()),
            ('?', self.compose_modes()),
            ('~', timed),
            // One picked and removed since still shows, to pick another.
            ('%', self.box_machines() || self.compose_picked.machine.is_some()),
            ('#', self.compose_offers_project()),
        ];
        shown.into_iter().filter(|(_, on)| *on).map(|(mark, _)| mark).collect()
    }

    /// On the worker the box names: its agent's level there, and those this task may have of its own.
    pub(super) fn box_levels(&self) -> Option<(Access, Vec<Access>)> {
        let draft = self.draft.as_ref()?;
        let (worker, runner) = (self.box_machine(draft)?, self.agent_runner(draft.agent.as_deref())?);
        Some((worker.access(runner), worker.task_levels(runner)))
    }

    /// The box's agent takes a permission mode, or one its call has; on a worker, a level of the task's own.
    fn compose_modes(&self) -> bool {
        if self.box_sends() {
            // One picked still shows where it cannot be had, to pick another.
            let some = self.box_levels().is_some_and(|(_, levels)| !levels.is_empty());
            return some || self.compose_picked.access.is_some();
        }
        let Some(plan) = self.compose_plan() else { return false };
        let called = || self.draft.as_ref().filter(|draft| self.box_calls(draft)).map(|draft| &draft.agents);
        self.takes_mode(&plan.agent) || called().is_some_and(|all| all.iter().any(|(name, _)| self.takes_mode(name)))
    }

    pub(super) fn compose_efforts(&self) -> Vec<String> {
        let Some(plan) = self.compose_plan() else { return Vec::new() };
        let (default, models, saved) = (self.default_agent(), &self.models, &self.saved_agents);
        let launch = agents::launch(Some(&plan.agent), default, models, saved, String::new());
        launch.map(|launch| models.levels(launch.runner, launch.model.as_deref())).unwrap_or_default()
    }

    pub fn compose_choices(&self) -> Option<Choices> {
        let draft = self.draft.clone()?;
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
        let project = if self.quick.is_some() { self.quick_project() } else { draft.project };
        let machine = draft.machine.clone().unwrap_or_else(|| HERE.to_string());
        let machine = self.compose_pickers().contains(&'%').then_some(machine);
        let mode = match self.box_sends() {
            true => self.compose_picked.access.map(Access::label),
            false => self.compose_picked.permission.map(|mode| mode.label()),
        };
        let permission = self.compose_pickers().contains(&'?').then(|| mode.unwrap_or("mode").into());
        Some(Choices { project, place, machine, agent: plan.agent, default, effort, permission, when })
    }

    pub fn compose_shown(&self) -> Vec<Shown> {
        let (Some(draft), Some(choices)) = (&self.draft, self.compose_choices()) else { return Vec::new() };
        let one = |mark: char| -> Option<Shown> {
            let shown = |label: String, set: bool| Shown { mark, label, set, colour: None, badge: None, branch: None };
            Some(match mark {
                NAME => {
                    let name = self.compose_name.as_str();
                    shown(if name.is_empty() { "name".into() } else { name.into() }, !name.is_empty())
                }
                '>' if self.compose_applet => {
                    let label = draft.repo.as_ref().map_or(GLOBAL, |repo| self.repo_of(repo).unwrap_or(repo));
                    let badge = Some(Badge::Folder);
                    Shown { badge, ..shown(label.into(), draft.repo.is_some()) }
                }
                '@' if self.compose_applet => shown(choices.agent.clone(), draft.agent.is_some()),
                '>' => {
                    let (label, badge, branch) = self.place_shown();
                    Shown { badge, branch, ..shown(label, self.place_set()) }
                }
                '@' => {
                    let label = self.agent_label(&choices.agent);
                    // An alias, or the worker on one, says the model it stands for: `astra · gpt-6.3-astra`.
                    let label = match self.alias(&choices.agent) {
                        Some((_, model)) => format!("{label} · {}", self.model_label(None, &model)),
                        None => label,
                    };
                    let colour = self.shown_colour(&choices.agent);
                    Shown { colour, ..shown(label, !choices.default) }
                }
                '!' => shown(choices.effort.clone()?, draft.effort.is_some()),
                '?' => shown(choices.permission.clone()?, choices.permission.as_deref() != Some("mode")),
                '~' => shown(choices.when.clone()?, self.compose_picked.when != Clock::Now),
                '%' => match &draft.machine {
                    Some(name) => shown(format!("on {name}"), true),
                    None => shown(HERE.into(), false),
                },
                _ => shown(choices.project.clone().unwrap_or_else(|| "no project".into()), choices.project.is_some()),
            })
        };
        self.compose_pickers().into_iter().filter_map(one).collect()
    }

    /// Where the task goes, its badge and its branch: `app` (a new branch), `app` on `main`, `~/notes/`; with no worktree
    /// to choose, `app · new workspace`, `new workspace`.
    fn place_shown(&self) -> (String, Option<Badge>, Option<String>) {
        let draft = self.draft.as_ref();
        let choice = self.compose_worktree();
        let (dir, branch) = self.compose_plan().map_or((None, None), |plan| (plan.dir, plan.branch));
        // Both by the repository, also from a worktree of it: the branch says which checkout.
        match (&choice, &branch) {
            (Some(choice), _) if choice.there => {
                return (choice.repo.clone(), Some(Badge::Branch), Some(choice.branch.clone()));
            }
            (Some(choice), _) if choice.new => return (choice.repo.clone(), Some(Badge::NewBranch), None),
            (Some(choice), Some(_)) => return (choice.repo.clone(), Some(Badge::Branch), branch),
            // Nothing to choose, e.g. a routine's: the checkout its line names.
            (None, Some(_)) if self.compose_where().is_none() => {
                if let Some(dir) = dir {
                    return (self.repo_of(&dir).map_or(dir.clone(), str::to_string), Some(Badge::Branch), branch);
                }
            }
            _ => {}
        }
        let place = match () {
            // An agent's own folder is no choice to show; a routine's is its scope.
            _ if self.compose_agent.is_some() => None,
            _ if self.compose_routine && self.routine_repo(self.routine_dir().as_ref()).is_none() => {
                Some(GLOBAL.into())
            }
            _ if self.box_sends() => {
                Some(draft.and_then(|draft| draft.repo.clone()).unwrap_or_else(|| "pick a folder".into()))
            }
            // With no place, a project's task works in its notes: said here alone, never in the state's plan.
            _ => dir.or_else(|| {
                draft
                    .and_then(|draft| draft.project.as_deref())
                    .filter(|name| self.project_home(name).is_some())
                    .map(|name| if self.tag_given(name).is_some() { "its folder" } else { "its notes folder" }.into())
            }),
        };
        let folder = place.is_some() && branch.is_none() && !self.box_sends();
        let label = match (place, self.compose_where()) {
            (Some(place), Some(goes)) if choice.is_none() => format!("{place} · {goes}"),
            (Some(place), _) => place,
            (None, Some(goes)) => goes.into(),
            (None, None) => "no repository".into(),
        };
        (label, folder.then_some(Badge::Folder), None)
    }

    /// Where it goes is the user's choice, not the box's default.
    pub(super) fn place_set(&self) -> bool {
        let stays = self.compose_where().is_some() && !self.compose_worktree;
        // One a machine fills in is not the user's.
        let named = !self.box_sends() && self.draft.as_ref().is_some_and(|draft| draft.repo.is_some())
            || self.compose_picked.repo.is_some();
        stays || named || self.compose_picked.no_repo || self.compose_folder().is_some()
    }

    pub(super) fn compose_offers_project(&self) -> bool {
        self.any_project() || self.draft.as_ref().is_some_and(|draft| draft.project.is_some())
    }

    pub fn compose_attached(&self) -> Vec<Attached> {
        if self.compose.is_none() {
            return Vec::new();
        }
        let pills = self.quick_pills().unwrap_or_default().iter().map(|pill| Attached::Pill(pill.kind()));
        let folder = self.compose_folder().map(|_| Attached::Folder);
        let snapshots = self.capture.iter().flat_map(|draft| &draft.materials).map(|m| Attached::Snapshot(m.n));
        let images = (0..self.compose_images().len()).map(Attached::Image);
        pills.chain(folder).chain(snapshots).chain(images).collect()
    }

    pub fn compose_tip(&self) -> Option<String> {
        if matches!(self.inline_input, Some(InlineInput::Name { .. })) {
            return Some("↵ takes the name · Esc cancels".into());
        }
        let status = self.compose_status()?;
        let asks = self.capture.as_ref().is_some_and(|draft| draft.asked);
        if asks || self.picker_menu().is_some() || self.dropdown().is_some() {
            return Some(status);
        }
        if self.compose_applet {
            return None;
        }
        let when = self.compose_picked.when;
        Some(match self.compose_plan()?.starts {
            _ if self.quick.is_some() => "⌘↵ starts it now".into(),
            false => "nothing starts".into(),
            true if when != Clock::Now => format!("starts {}", when.label(self.now, &self.zone)),
            true => "⌘⇧↵ for later".into(),
        })
    }

    pub(super) fn quick_project(&self) -> Option<String> {
        let quick = self.quick.as_ref().filter(|_| self.compose.is_some())?;
        self.line.as_ref().and_then(|line| line.project.clone()).or_else(|| quick.project.clone())
    }
}
