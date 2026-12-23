//! The new-task box on a line of two `@` tags or more (`calls` flag): who it calls, what ↵ starts and
//! why it may not. The picker's agent is then the mediator. Design: `docs/ai/agents-call.md`.

use super::Model;
use super::rounds::{TOO_MANY, and};
use crate::call;
use crate::compose::Draft;
use crate::features::Feature;

/// What the box says of a call before ↵.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct BoxCall {
    /// Each step's name and what happens in it.
    pub steps: [(&'static str, String); 2],
    /// `3 agents · up to 3 turns, not 1 · no builds`.
    pub cost: String,
}

impl Model {
    /// `draft`, read from the box's line, calls its agents: only the user's own words do. Not a quick
    /// note's, nor a routine's or an agent's line, which one agent writes.
    pub(super) fn box_calls(&self, draft: &Draft) -> bool {
        let task = self.quick.is_none() && !self.compose_routine && self.compose_agent.is_none();
        self.features.on(Feature::Calls) && draft.agents.len() > 1 && task && !self.compose_theirs
    }

    /// The call the box's line makes, as the box says it.
    pub fn compose_call(&self) -> Option<BoxCall> {
        let draft = self.compose_draft().filter(|draft| self.box_calls(draft))?;
        let names: Vec<&str> = draft.agents.iter().map(|(name, _)| name.as_str()).collect();
        let mediator = draft.agent.as_deref().unwrap_or(self.default_agent());
        let agents = names.len() + 1;
        let builds = if self.low_disk() { " · no builds" } else { "" };
        Some(BoxCall {
            steps: [
                ("1 Apart", format!("{} each answer alone, in their own worktree", and(&names))),
                ("2 Answer", format!("{mediator} makes the change and gives you one answer")),
            ],
            cost: format!("{agents} agents · up to {agents} turns, not 1{builds}"),
        })
    }

    /// Why ↵ does not start the box's call; its line stays.
    pub(super) fn box_call_refused(&self) -> Option<&'static str> {
        let draft = self.compose_draft().filter(|draft| self.box_calls(draft))?;
        if !self.by_user {
            return Some("only the user calls several agents");
        }
        if draft.agents.len() > call::MOST {
            return Some(TOO_MANY);
        }
        if draft.machine.is_some() {
            return Some("a call runs on this Mac: pick this Mac, or tag one agent");
        }
        // Each needs a worktree of a repository.
        let place = match self.compose_taken() {
            Some(taken) => Some(taken.place.clone()),
            None => draft.repo.as_deref().and_then(|name| self.repo_named(name)).or(self.box_shared_place().0),
        };
        let listed =
            |place: String| self.repos.iter().any(|repo| super::worktrees::paths(repo).any(|path| *path == place));
        (!place.is_some_and(listed)).then_some("a call needs a repository, for its agents' worktrees: pick one")
    }
}

#[cfg(test)]
mod tests {
    use super::super::rounds::tests::system;
    use super::super::{Action, Effect, Model, Origin};
    use super::*;
    use crate::agents::Saved;
    use crate::call::{Phase, Seat};
    use crate::repos::{Repo, RepoDirs, Worktree};

    /// The box open on `line`, bob, alice, carol, dan and eve saved, `/code/app` listed.
    fn boxed(line: &str) -> Model {
        let mut m = Model::default();
        let names = ["bob", "alice", "carol", "dan", "eve"];
        let saved = names.map(|name| Saved::new(name.into(), Some("claude"), None, "Be brief."));
        system(&mut m, Action::SetSavedAgents { saved: saved.to_vec(), dir: None });
        system(&mut m, Action::SetRepoDirs { dirs: RepoDirs { worktrees: Some("/w".into()), ..Default::default() } });
        let repo =
            Repo { name: "app".into(), path: "/code/app".into(), branch: Some("main".into()), worktrees: Vec::new() };
        system(&mut m, Action::SetRepos { repos: vec![repo] });
        let agents = names.iter().chain(&["claude"]).map(|name| name.to_string()).collect();
        let names = crate::compose::Names { agents, skills: Vec::new() };
        system(&mut m, Action::Tick { now: 1_000 });
        m.update(Action::OpenCompose { text: line.into() });
        let (line, names) = (line.to_string(), Some(names));
        system(&mut m, Action::SetKnown { line, typing: None, names, paths: Vec::new(), entries: Vec::new() });
        // In this checkout.
        m.compose_worktree = false;
        m
    }

    fn enter(m: &mut Model) -> Vec<Effect> {
        m.update(Action::ComposeSubmit { open: true })
    }

    #[test]
    fn two_tags_call_two_agents_and_the_pickers_is_the_mediator() {
        let mut m = boxed("@bob @alice@high >app why is login slow? fix it");
        let call = m.compose_call().unwrap();
        assert_eq!(call.steps[0].1, "bob and alice each answer alone, in their own worktree");
        assert_eq!(call.steps[1].1, "claude makes the change and gives you one answer");
        assert_eq!(call.cost, "3 agents · up to 3 turns, not 1");
        assert_eq!(m.compose_plan().map(|plan| plan.agent).as_deref(), Some("claude"));
        system(&mut m, Action::DiskLow { low: true });
        assert!(m.compose_call().unwrap().cost.ends_with(" · no builds"));
        let effects = enter(&mut m);
        let task = m.tasks.get(1).unwrap();
        let call = task.board.as_ref().unwrap();
        assert_eq!((task.title.as_str(), task.agent.as_deref()), ("why is login slow? fix it", None));
        let members: Vec<_> = call.members.iter().map(|m| (m.name.as_str(), m.effort.as_deref(), &m.seat)).collect();
        assert_eq!(members, [("bob", None, &Seat::Making), ("alice", Some("high"), &Seat::Making)]);
        assert!(call.no_builds && call.phase == Phase::Apart && m.compose.is_none());
        assert_eq!(effects.iter().filter(|e| matches!(e, Effect::AddWorktree { .. })).count(), 2, "{effects:?}");
        assert!(!effects.iter().any(|e| matches!(e, Effect::StartAgent { .. })));
        // Its first message shows both tags as pills.
        let parts = crate::compose::parts(task.line.as_deref().unwrap(), task);
        let tags = parts.iter().filter(|part| matches!(part, crate::compose::Part::Tag { mark: '@', .. }));
        assert_eq!(tags.count(), 2);
    }

    #[test]
    fn in_a_new_worktree_the_members_start_from_it_once_made() {
        let mut m = boxed("@bob @alice >app fix it");
        m.compose_worktree = true;
        let made = |effects: &[Effect]| -> Vec<(String, Option<String>)> {
            let new = effects.iter().filter_map(|effect| match effect {
                Effect::AddWorktree { path, from, .. } => Some((path.clone(), from.clone())),
                _ => None,
            });
            new.collect()
        };
        let first = made(&enter(&mut m));
        let [(path, None)] = &first[..] else { panic!("the task's own first: {first:?}") };
        assert_eq!(m.tasks.get(1).and_then(|task| task.board.as_ref()).map(|call| call.phase), Some(Phase::Filed));
        let mut repos = m.repos.clone();
        let name = path.rsplit('/').next().unwrap().to_string();
        let new = Worktree { name: name.clone(), path: path.clone(), branch: Some(name), locked: false };
        repos[0].worktrees.push(new);
        let (repo, path) = ("/code/app".to_string(), path.clone());
        let done = Action::WorktreeAdded { repo, path: path.clone(), asked: path.clone(), fresh: true, repos };
        let members = made(&system(&mut m, done));
        assert_eq!(members.len(), 2, "{members:?}");
        assert!(members.iter().all(|(_, from)| *from == Some(path.clone())), "{members:?}");
    }

    #[test]
    fn picking_the_mediator_keeps_the_tags() {
        let mut m = boxed("@bob @alice >app fix it");
        m.update(Action::ComposePick { mark: '@', name: Some("carol".into()) });
        assert_eq!(m.compose_line().map(String::as_str), Some("@bob @alice >app fix it"));
        assert!(m.compose_call().unwrap().steps[1].1.starts_with("carol "));
        enter(&mut m);
        assert_eq!(m.tasks.get(1).and_then(|task| task.agent.as_deref()), Some("carol"));
    }

    #[test]
    fn a_call_filed_for_later_calls_nobody_yet() {
        let mut m = boxed("@bob @alice >app fix it");
        let effects = m.update(Action::ComposeSubmit { open: false });
        assert!(!effects.iter().any(|e| matches!(e, Effect::AddWorktree { .. } | Effect::StartAgent { .. })));
        assert_eq!(m.tasks.get(1).and_then(|task| task.board.as_ref()).map(|call| call.phase), Some(Phase::Filed));
    }

    #[test]
    fn a_call_that_cannot_run_says_why_and_keeps_the_line() {
        for (line, why) in [
            ("@bob @alice @carol @dan @eve >app fix it", TOO_MANY),
            ("@bob @alice fix it", "a call needs a repository, for its agents' worktrees: pick one"),
        ] {
            let mut m = boxed(line);
            assert_eq!(enter(&mut m), [], "{line}");
            assert_eq!((m.compose_note(), m.compose_line().map(String::as_str)), (Some(why), Some(line)));
            assert!(m.tasks.list.is_empty());
        }
        let mut m = boxed("@bob @alice >app fix it");
        m.update(Action::ComposeSubmit { open: false }.sent_by(Origin::Socket));
        assert!(m.tasks.list.is_empty(), "a client calls nobody");
    }

    #[test]
    fn one_agent_or_the_flag_off_is_as_ever() {
        let mut m = boxed("@bob @Bob >app fix it");
        assert_eq!(m.compose_call(), None);
        enter(&mut m);
        let of = |m: &Model| m.tasks.get(1).map(|task| (task.agent.clone(), task.board.is_some()));
        assert_eq!(of(&m), Some((Some("bob".into()), false)));
        let mut m = boxed("@bob @alice >app fix it");
        m.features = m.features.with(Feature::Calls, false);
        assert_eq!(m.compose_call(), None);
        enter(&mut m);
        assert_eq!(of(&m), Some((Some("alice".into()), false)), "the last counts");
    }
}
