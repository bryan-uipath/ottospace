//! The new-task box on a line of two `@` tags or more (`calls` flag): who it calls, what ↵ starts and
//! why it may not. The picker's agent is then the mediator. Design: `docs/ai/agents-call.md`.

use super::Model;
use super::rounds::{TOO_MANY, and};
use crate::agents::Permission;
use crate::call;
use crate::compose::Draft;
use crate::features::Feature;
use crate::talk::unasked;

/// What the box says of a call before ↵.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct BoxCall {
    /// Each step's name and what happens in it.
    pub steps: [(&'static str, String); 2],
    /// `3 agents · up to 3 turns, not 1 · no builds · all in auto, acting unasked`.
    pub cost: String,
}

/// What an agent in `mode` does without asking, after the mode's name; none: it asks.
pub(super) fn freely(mode: Permission) -> &'static str {
    match mode {
        Permission::AcceptEdits => ", editing unasked",
        _ if unasked(mode.id()).is_some() => ", acting unasked",
        _ => "",
    }
}

impl Model {
    /// `draft`, read from the box's line, tags several agents to call. Not a quick note's, nor a routine's
    /// or an agent's line, which one agent writes.
    pub(super) fn box_calls(&self, draft: &Draft) -> bool {
        draft.agents.len() > 1 && self.box_may_call()
    }

    fn box_may_call(&self) -> bool {
        let task = self.quick.is_none() && !self.compose_routine && self.compose_agent.is_none();
        self.features.on(Feature::Calls) && task
    }

    /// Whether the box's line may say `+shared` (`compose::Draft::shared`): a call of the user's own words.
    pub(super) fn box_shares(&self) -> bool {
        self.box_may_call() && !self.compose_theirs
    }

    /// The call the box's line makes, as the box says it.
    pub fn compose_call(&self) -> Option<BoxCall> {
        let draft = self.compose_draft().filter(|draft| self.box_calls(draft) && !self.compose_theirs)?;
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

    /// The mode the user picked, who starts in it and who has none: ` · bob in auto, acting unasked; codex keeps its
    /// own rules`.
    fn call_mode(&self, members: &[&str], mediator: &str) -> String {
        let Some(mode) = self.compose_picked.permission else { return String::new() };
        let mut all = members.to_vec();
        let same =
            |name: &&str| name.eq_ignore_ascii_case(mediator) && self.takes_mode(name) == self.takes_mode(mediator);
        if !all.iter().any(same) {
            all.push(mediator);
        }
        let (into, not): (Vec<&str>, Vec<&str>) = all.into_iter().partition(|name| self.takes_mode(name));
        let how = freely(mode);
        let not = match &not[..] {
            [] => return format!(" · all in {}{how}", mode.label()),
            [one] => format!("{one} keeps its own rules"),
            more => format!("{} keep their own rules", and(more)),
        };
        // None of them takes it: said, never dropped.
        if into.is_empty() {
            return format!(" · {not}");
        }
        format!(" · {} in {}{how}; {not}", and(&into), mode.label())
    }

    /// The agents ↵ calls, each with its effort; none: the line calls nobody. `Err`: why it does not, the
    /// line kept.
    pub(super) fn box_called(&self) -> Result<Vec<(String, Option<String>)>, &'static str> {
        let Some(draft) = self.compose_draft().filter(|draft| self.box_calls(draft)) else { return Ok(Vec::new()) };
        // Each agent is a turn the user pays: a client's words, or its ↵, call none.
        if !self.by_user || self.compose_theirs {
            return Err("only a line you wrote calls several agents: write it again");
        }
        if draft.agents.len() > call::MOST {
            return Err(TOO_MANY);
        }
        if draft.machine.is_some() {
            return Err("a call runs on this Mac: pick this Mac, or tag one agent");
        }
        if !self.compose_plan().is_some_and(|plan| plan.starts) {
            return Err("the picked agent cannot start: pick another to answer");
        }
        // Each needs a worktree of a repository: the folder the task will have, as `call_begin` finds it.
        let taken = self.compose_taken().map(|taken| taken.place.clone());
        let named = || draft.repo.as_deref().and_then(|name| self.repo_named(name));
        let shared = || {
            let (repo, folder) = self.box_shared_place();
            folder.or(repo)
        };
        let dir = taken.or_else(named).or_else(shared);
        match dir.is_some_and(|dir| self.checkout_at(&dir).is_some()) {
            true => Ok(draft.agents),
            false => Err("a call needs a repository, for its agents' worktrees: pick one"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::rounds::tests::{made, starts, system};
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
        // Its mediator is the one the box said, whatever the default is by then.
        assert_eq!((task.title.as_str(), task.agent.as_deref()), ("why is login slow? fix it", Some("claude")));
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
    fn shared_among_the_tags_lets_the_agents_see_each_others_panes() {
        let mut m = boxed("@bob @alice +Shared >app why is login slow?");
        let call = m.compose_call().unwrap();
        assert!(call.steps[0].1.ends_with("own worktree; they see each other's terminals and pages"), "{call:?}");
        assert_eq!(call.cost, "3 agents · up to 3 turns, not 1 · shared");
        assert!(m.compose_spans().iter().any(|span| span.mark == '+'));
        enter(&mut m);
        let task = m.tasks.get(1).unwrap();
        assert!(task.title == "why is login slow?" && task.board.as_ref().unwrap().shared);
        let parts = crate::compose::parts(task.line.as_deref().unwrap(), task);
        assert!(parts.contains(&crate::compose::Part::Tag { mark: '+', word: "+Shared".into() }), "{parts:?}");
    }

    #[test]
    fn shared_counts_only_in_the_users_own_call() {
        for line in [
            "@bob @alice >app fix it",
            "@bob @alice >app fix it +shared",
            "@bob @alice >app \"+shared\" fix it",
            "@bob @alice >app fix it\n+shared",
            "@bob @alice >app +sharedly fix it",
        ] {
            let mut m = boxed(line);
            assert!(!m.compose_call().unwrap().cost.contains("shared"), "{line}");
            assert!(m.compose_spans().iter().all(|span| span.mark != '+'), "{line}");
            enter(&mut m);
            assert!(!m.tasks.get(1).unwrap().board.as_ref().unwrap().shared, "{line}");
        }
        // One agent, or the flag off: as ever, a word of the title.
        for (line, on) in [("@bob +shared >app fix it", true), ("@bob @alice +shared >app fix it", false)] {
            let mut m = boxed(line);
            m.features = m.features.with(Feature::Calls, on);
            enter(&mut m);
            assert_eq!(m.tasks.get(1).unwrap().title, "+shared fix it", "{line}");
        }
        // A client's words in the box, by the user's ↵; and a client's line.
        let mut m = boxed("@bob @alice +shared >app fix it");
        m.compose_theirs = true;
        assert!(!m.compose_draft().unwrap().shared && m.compose_spans().iter().all(|span| span.mark != '+'));
        assert!(enter(&mut m).is_empty() && m.tasks.list.is_empty());
        let m = boxed("");
        assert!(!m.draft_knowing("@bob @alice +shared fix it", &m.known, false).shared);
    }

    /// A saved agent named `ana@high` is not ana; `bob@high` is bob.
    #[test]
    fn shared_counts_the_agents_the_call_does() {
        for (line, agents) in [("@ana @ana@high +shared >app fix it", 2), ("@ana @ana@low +shared >app fix it", 1)] {
            let mut m = boxed(line);
            let saved = ["ana", "ana@high"].map(|name| Saved::new(name.into(), Some("claude"), None, "x"));
            system(&mut m, Action::SetSavedAgents { saved: saved.to_vec(), dir: None });
            let agents_known = vec!["ana".to_string(), "ana@high".into(), "claude".into()];
            let names = Some(crate::compose::Names { agents: agents_known, skills: Vec::new() });
            let line = line.to_string();
            system(&mut m, Action::SetKnown { line, typing: None, names, paths: Vec::new(), entries: Vec::new() });
            let draft = m.compose_draft().unwrap();
            assert_eq!((draft.agents.len(), draft.shared), (agents, agents == 2));
            enter(&mut m);
            let call = m.tasks.get(1).and_then(|task| task.board.as_ref());
            assert_eq!(call.map(|call| call.shared), (agents == 2).then_some(true));
        }
    }

    #[test]
    fn a_shared_call_filed_for_later_stays_shared_and_is_consented_to() {
        let mut m = boxed("@bob @alice +shared >app fix it");
        m.update(Action::ComposeSubmit { open: false });
        let task = m.tasks.get(1).unwrap();
        let runs = crate::later::Runs::of(task);
        let mut call = task.board.clone().unwrap();
        call.restored(|_| true);
        assert!(call.shared && runs.shared);
        m.tasks.get_mut(1).unwrap().board.as_mut().unwrap().shared = false;
        assert_ne!(runs, crate::later::Runs::of(m.tasks.get(1).unwrap()));
    }

    /// `m`'s box with cody, a saved agent on Codex, and the user's pick of `mode`.
    fn with_codex(line: &str, mode: &str) -> Model {
        let mut m = boxed(line);
        let on = |name: &str, runner| Saved::new(name.into(), Some(runner), None, "x");
        let saved = vec![on("bob", "claude"), on("alice", "claude"), on("cody", "codex")];
        system(&mut m, Action::SetSavedAgents { saved, dir: None });
        let agents = ["bob", "alice", "cody", "claude", "codex"].map(String::from).to_vec();
        let names = Some(crate::compose::Names { agents, skills: Vec::new() });
        system(
            &mut m,
            Action::SetKnown { line: line.into(), typing: None, names, paths: Vec::new(), entries: Vec::new() },
        );
        m.update(Action::ComposePick { mark: '?', name: Some(mode.into()) });
        m
    }

    /// Each agent's mode: the mediator's, then the members'.
    fn modes(m: &Model) -> Vec<Option<Permission>> {
        (1..=3).map(|id| m.tasks.get(id).unwrap().permission).collect()
    }

    #[test]
    fn the_picked_mode_is_every_agents_whose_runner_has_modes() {
        use Permission::{Auto, Plan};
        for (line, mode, says, are) in [
            ("@bob @alice >app fix it", "auto", " · all in auto, acting unasked", [Some(Auto); 3]),
            ("@bob @alice >app fix it", "plan", " · all in plan", [Some(Plan); 3]),
            (
                "@bob @cody >app fix it",
                "auto",
                " · bob and claude in auto, acting unasked; cody keeps its own rules",
                [Some(Auto), Some(Auto), None],
            ),
            ("@bob @alice >app fix it", "default mode", "not 1", [None; 3]),
        ] {
            let mut m = with_codex(line, mode);
            let cost = m.compose_call().unwrap().cost;
            assert!(cost.ends_with(says), "{cost}");
            enter(&mut m);
            assert_eq!(modes(&m), are, "{line} {mode}");
        }
        // The mediator on Codex: the picker is there for bob, and the mode is not the mediator's.
        let mut m = with_codex("@bob @alice >app fix it", "accept edits");
        m.update(Action::ComposePick { mark: '@', name: Some("codex".into()) });
        let cost = m.compose_call().unwrap().cost;
        assert!(
            cost.ends_with(" · bob and alice in accept edits, editing unasked; codex keeps its own rules"),
            "{cost}"
        );
        assert!(m.compose_pickers().contains(&'?'));
        enter(&mut m);
        assert_eq!(modes(&m), [None, Some(Permission::AcceptEdits), Some(Permission::AcceptEdits)]);
        // None of them has modes: nothing to pick, and the pick made before is said to reach no one.
        let mut m = with_codex("@cody @codex >app fix it", "auto");
        m.update(Action::ComposePick { mark: '@', name: Some("codex".into()) });
        let cost = m.compose_call().unwrap().cost;
        assert!(
            !m.compose_pickers().contains(&'?') && cost.ends_with(" · cody and codex keep their own rules"),
            "{cost}"
        );
        enter(&mut m);
        assert_eq!(modes(&m), [None; 3]);
    }

    /// The mediator picked again on a filed call: in the call's mode too, or said to have none.
    #[test]
    fn a_filed_calls_new_mediator_is_in_its_mode() {
        let mut m = with_codex("@cody @codex >app fix it", "plan");
        assert!(m.compose_call().unwrap().steps[1].1.contains("plans the change for you to approve"));
        m.update(Action::ComposeSubmit { open: false });
        let pick = |m: &mut Model, name: &str| {
            let agent = crate::model::start_picks::StartPick::Agent;
            let at = m.start_rows(1, agent).iter().position(|row| row.name == name).unwrap();
            let mut effects = Vec::new();
            m.by_user = true;
            m.start_pick(1, agent, at, &mut effects);
            m.by_user = false;
            (m.tasks.get(1).unwrap().permission, effects)
        };
        assert_eq!(pick(&mut m, "alice"), (Some(Permission::Plan), vec![]));
        let (mode, said) = pick(&mut m, "cody");
        assert!(mode.is_none() && matches!(&said[..], [Effect::Notice { text }] if text.starts_with("cody has no")));
        assert_eq!(pick(&mut m, "bob"), (Some(Permission::Plan), vec![]));
        // One that acts unasked in it is said too.
        let mut m = with_codex("@bob @alice >app fix it", "auto");
        m.update(Action::ComposeSubmit { open: false });
        let said = Effect::Notice { text: "alice starts in auto, acting unasked".into() };
        assert_eq!(pick(&mut m, "alice"), (Some(Permission::Auto), vec![said]));
        // Filed with none that has modes: the pick is the call's still.
        let mut m = with_codex("@cody @codex >app fix it", "plan");
        m.update(Action::ComposePick { mark: '@', name: Some("codex".into()) });
        m.update(Action::ComposeSubmit { open: false });
        assert_eq!(pick(&mut m, "bob").0, Some(Permission::Plan));
        // Handed to another agent once over, whatever mode the one before went on to: the call's.
        m.tasks.get_mut(1).unwrap().board.as_mut().unwrap().phase = Phase::Over;
        m.tasks.set_permission(1, Some(Permission::Auto));
        m.continue_with(1, "alice".into(), &mut Vec::new());
        assert_eq!(m.tasks.get(1).unwrap().permission, Some(Permission::Plan));
    }

    /// An arm is of the call as filed: its mode, and that it has not begun. One written before those were kept holds.
    #[test]
    fn an_armed_calls_mode_or_phase_changed_in_its_file_disarms_it() {
        let mut m = with_codex("@bob @alice >app fix it", "default mode");
        m.update(Action::ComposeSubmit { open: false });
        let task = m.tasks.get(1).unwrap().clone();
        let mut arms = crate::later::Arms::default();
        arms.arm(task.id, crate::later::Runs::of(&task), 1_000);
        let changed = |change: &dyn Fn(&mut call::Call)| {
            let mut task = task.clone();
            change(task.board.as_mut().unwrap());
            arms.changed(task.id, &crate::later::Runs::of(&task), &Default::default()) == Some(None)
        };
        assert!(changed(&|_| {}));
        assert!(!changed(&|call| call.mode = Some(Permission::Auto)));
        assert!(!changed(&|call| call.members[0].mode = Some(Permission::Auto)));
        assert!(!changed(&|call| call.phase = Phase::Over));
        let kept = serde_json::to_value(&arms.arms[0]).unwrap();
        let had = ["modes", "call_mode", "begun"].iter().any(|new| kept["runs"].get(*new).is_some());
        assert!(!had && serde_json::from_value::<crate::later::Arm>(kept).unwrap() == arms.arms[0]);
    }

    /// Each member is started in the mode, the ones that hold it back too: its task's and its CLI's arguments.
    #[test]
    fn each_member_starts_in_the_picked_mode() {
        for mode in Permission::ALL {
            let mut m = with_codex("@bob @alice >app fix it", mode.label());
            let effects = enter(&mut m);
            let paths: Vec<String> = (effects.iter())
                .filter_map(|effect| match effect {
                    Effect::AddWorktree { path, .. } => Some(path.clone()),
                    _ => None,
                })
                .collect();
            let all: Vec<&str> = paths.iter().map(String::as_str).collect();
            assert_eq!(all.len(), 2);
            for path in &all {
                let started = starts(&made(&mut m, path, &all));
                let [(_, launch, _)] = &started[..] else { panic!("{started:?}") };
                assert_eq!(launch.mode_args(), ["--permission-mode", mode.id()]);
            }
            assert_eq!(modes(&m), [Some(mode); 3]);
        }
    }

    /// No client's pick counts, and a mode changed in one agent's conversation is that agent's.
    #[test]
    fn a_calls_mode_is_the_users_alone_and_each_tabs_its_own() {
        let mut m = with_codex("@bob @alice >app fix it", "default mode");
        m.update(Action::ComposePick { mark: '?', name: Some("auto".into()) }.sent_by(Origin::Socket));
        enter(&mut m);
        assert_eq!(modes(&m), [None; 3]);
        // Changed in bob's conversation, it is kept for bob's next start, and is his alone.
        let bob = crate::talk::Subject::Task(2);
        m.keep_permission(&bob, Permission::Auto);
        assert_eq!(modes(&m), [None, Some(Permission::Auto), None]);
        assert_eq!(m.picked_permission(&bob), Some(Permission::Auto));
    }

    /// Filed for later, the mode is each member's as the box said it, and part of what was consented to.
    #[test]
    fn a_filed_calls_mode_is_kept_and_reaches_no_agent_it_did_not() {
        let mut m = with_codex("@bob @cody >app fix it", "auto");
        m.update(Action::ComposeSubmit { open: false });
        let runs = crate::later::Runs::of(m.tasks.get(1).unwrap());
        assert_eq!(runs.modes, [("bob".to_string(), Permission::Auto)]);
        let file = serde_json::to_string(m.tasks.get(1).unwrap().board.as_ref().unwrap()).unwrap();
        let mut call: call::Call = serde_json::from_str(&file).unwrap();
        call.restored(|_| true);
        assert_eq!(Some(&call), m.tasks.get(1).unwrap().board.as_ref());
        // bob moved to Codex since, picked `plan`: out, and says why, never at work without it. So the mediator.
        let mut m = with_codex("@bob @alice >app fix it", "plan");
        m.update(Action::ComposeSubmit { open: false });
        let codex = |name: &str| Saved::new(name.into(), Some("codex"), None, "x");
        let alice = Saved::new("alice".into(), Some("claude"), None, "x");
        system(&mut m, Action::SetSavedAgents { saved: vec![codex("bob"), alice.clone()], dir: None });
        m.tasks.get_mut(1).unwrap().agent = Some("bob".into());
        let host = crate::talk::Subject::Task(1);
        m.update(Action::TaskTalk { id: 1 });
        let why = m.talk_note().unwrap_or_default();
        assert!(m.agent_start(&host).is_none() && why.starts_with("bob's runner has no plan mode now"), "{why}");
        m.tasks.get_mut(1).unwrap().agent = Some("claude".into());
        m.update(Action::TalkStart);
        let call = m.tasks.get(1).unwrap().board.as_ref().unwrap();
        assert_eq!(call.members[0].seat, Seat::Out("its runner has no plan mode now".into()));
        assert_eq!(call.members[1].seat, Seat::Making);

        let mut m = with_codex("@bob @cody >app fix it", "auto");
        m.update(Action::ComposeSubmit { open: false });
        // cody moved to Claude Code since: it asks, as the box said.
        let saved = ["bob", "cody"].map(|name| Saved::new(name.into(), Some("claude"), None, "x")).to_vec();
        system(&mut m, Action::SetSavedAgents { saved, dir: None });
        m.update(Action::TaskTalk { id: 1 });
        m.update(Action::TalkStart);
        assert_eq!(modes(&m), [Some(Permission::Auto), Some(Permission::Auto), None]);
        m.tasks.get_mut(1).unwrap().board.as_mut().unwrap().members[1].mode = Some(Permission::Auto);
        assert_ne!(runs.modes, crate::later::Runs::of(m.tasks.get(1).unwrap()).modes);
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
        m.compose_theirs = true;
        assert_eq!((enter(&mut m), m.compose_call()), (vec![], None), "nor do its words, by the user's ↵");
        assert!(m.compose_note().is_some_and(|why| why.starts_with("only a line you wrote")));
        m.compose_theirs = false;
        system(&mut m, Action::SetSavedAgents { saved: vec![Saved::new("ana".into(), None, None, "x")], dir: None });
        m.compose_picked.agent = Some("ana".into());
        assert_eq!(enter(&mut m), []);
        assert!(m.compose_note().is_some_and(|why| why.starts_with("the picked agent cannot start")));
    }

    #[test]
    fn a_folder_in_the_repository_is_its_checkout_and_one_outside_is_none() {
        for (place, calls) in [("/code/app/src", true), ("/code/other", false)] {
            let mut m = boxed("@bob @alice fix ~/x/");
            m.compose_folder = Some(super::super::Taken { typed: "~/x/".into(), place: place.into(), repo: None });
            m.update(Action::ComposeSubmit { open: false });
            assert_eq!(!m.tasks.list.is_empty(), calls, "{place}: {:?}", m.compose_note());
        }
    }

    #[test]
    fn a_call_for_later_keeps_the_workspaces_repository() {
        let mut m = boxed("@bob @alice >app fix it");
        enter(&mut m);
        // In that task's workspace, with no repository named.
        m.update(Action::OpenCompose { text: "@bob @alice fix more".into() });
        let names = Some(m.known.names.clone());
        let line = "@bob @alice fix more".to_string();
        system(&mut m, Action::SetKnown { line, typing: None, names, paths: Vec::new(), entries: Vec::new() });
        m.update(Action::ComposeSubmit { open: false });
        assert_eq!((m.tasks.list.len(), m.compose_note()), (2, None));
        assert_eq!(m.tasks.list.last().and_then(|task| task.dir()).map(String::as_str), Some("/code/app"));
    }

    #[test]
    fn a_filed_calls_agents_are_consented_to_and_its_mediator_picked_apart() {
        let mut m = boxed("@bob @alice >app fix it");
        m.update(Action::ComposeSubmit { open: false });
        let runs = crate::later::Runs::of(m.tasks.get(1).unwrap());
        m.tasks.get_mut(1).unwrap().board.as_mut().unwrap().members[0].name = "eve".into();
        assert_ne!(runs, crate::later::Runs::of(m.tasks.get(1).unwrap()));
        let agent = crate::model::start_picks::StartPick::Agent;
        let at = m.start_rows(1, agent).iter().position(|row| row.name == "carol").unwrap();
        m.by_user = true;
        m.start_pick(1, agent, at, &mut Vec::new());
        let task = m.tasks.get(1).unwrap();
        assert_eq!((task.agent.as_deref(), task.line.as_deref()), (Some("carol"), Some("@bob @alice >app fix it")));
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
