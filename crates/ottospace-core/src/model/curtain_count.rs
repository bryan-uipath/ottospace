//! What the Curtain counts, by listed repository and in none: the tasks and terminal sessions the status bar
//! counts (`Model::agents`), each once, so the rows add up to it, and then what this Mac's worker runs for
//! other Macs, which is in no list here. Never by what a city draws.

use super::repo_dots::Activity;
use super::worktrees::paths;
use super::{Model, Owner};
use crate::curtain::Count;
use crate::sessions::{CardState, PaneAgent};
use crate::tasks::{Group, Task};

/// Its agents counted (`Model::curtain_tally`).
pub(crate) struct Tally {
    /// Each listed repository's, in Repos' order.
    pub(crate) repos: Vec<Count>,
    /// Those in no listed repository.
    pub(crate) elsewhere: Count,
}

impl Model {
    pub(crate) fn curtain_tally(&self) -> Tally {
        let mut tally = Tally { repos: vec![Count::default(); self.repos.len()], elsewhere: Count::default() };
        let mut add = |checkout: Option<&str>, to: fn(&mut Count) -> &mut usize| {
            let home = checkout.and_then(|at| self.repos.iter().position(|repo| paths(repo).any(|path| path == at)));
            *to(home.map_or(&mut tally.elsewhere, |at| &mut tally.repos[at])) += 1;
        };
        for task in self.tasks.list.iter().filter(|task| self.curtain_counts(task)) {
            // Its group first: few run or wait, and its checkout is looked for in them all.
            let to: fn(&mut Count) -> &mut usize = match task.group() {
                Some(Group::Running) if self.task_activity(task) == Activity::Working => |n| &mut n.working,
                Some(Group::Running) => |n| &mut n.waiting,
                Some(Group::NeedsYou) => |n| &mut n.needs_you,
                _ => continue,
            };
            add(self.task_checkout(task), to);
        }
        for card in self.session_cards() {
            // Its shell's folder not known: its process's.
            let process = || self.pane_agents.iter().find(|p| Some(p.pane) == card.row.pane).map(|p| p.cwd.as_str());
            let at = self.card_checkout(&card).or_else(|| self.checkout_at(process()?));
            match card.state {
                CardState::NeedsYou => add(at, |n| &mut n.needs_you),
                CardState::Running => add(at, |n| &mut n.working),
                CardState::Ended => {}
            }
        }
        // An agent CLI in a pane whose session is not known: in no count of the status bar's, but its city shows it.
        for pane in self.pane_agents.iter().filter(|p| self.pane_alone(p)) {
            if let Some(at) = self.checkout_at(&pane.cwd) {
                add(Some(at), |n| &mut n.working);
            }
        }
        for job in &self.hosted {
            add(self.checkout_at(&job.dir), if job.asks { |n| &mut n.needs_you } else { |n| &mut n.working });
        }
        tally
    }

    /// The status bar's agents and what this Mac's worker runs: the line under the face.
    pub fn curtain_agents(&self) -> crate::status_bar::Agents {
        let mut agents = self.agents();
        agents.needs_you += self.hosted.iter().filter(|job| job.asks).count();
        agents.working += self.hosted.iter().filter(|job| !job.asks).count();
        agents
    }

    /// `curtain_tally` counts this task.
    pub(crate) fn curtain_counts(&self, task: &Task) -> bool {
        match task.group() {
            Some(Group::Running) => true,
            Some(Group::NeedsYou) => !self.snoozed(task.id),
            _ => false,
        }
    }

    /// No task or session counted is this pane's agent, as far as is known.
    fn pane_alone(&self, p: &PaneAgent) -> bool {
        let known = self.in_panes.iter().any(|at| at.pane == p.pane);
        let listed = || self.found.iter().any(|s| Self::found_runs(s) && s.runner == p.runner && s.cwd == p.cwd);
        let runs = |task: &Task| matches!(task.group(), Some(Group::Running | Group::NeedsYou));
        let tasks = || {
            let tab = self.tab_of(p.pane).and_then(|id| self.tabs.iter().find(|tab| tab.id == id));
            tab.is_some_and(|tab| matches!(tab.space, Owner::Task { id } if self.tasks.live(id).is_some_and(runs)))
        };
        self.pane(p.pane).is_some() && !known && !listed() && !tasks()
    }
}
