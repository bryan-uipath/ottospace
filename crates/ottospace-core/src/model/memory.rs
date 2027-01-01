//! Each agent's memory (`crate::memory`): which file a task's agent saves to, a save checked, and
//! what a new session is given.

use super::Model;
use crate::memory::{self, Op, Scope};
use crate::tasks::TaskId;
use crate::workers::WorkerId;

/// A save, checked: the file it goes to, whose, and what changes. The shell applies it to the
/// file as it reads then (`memory::apply`), the user's edits kept, and sends `AgentMemory`.
#[derive(Debug, PartialEq)]
pub struct Save {
    pub path: String,
    /// The agent's name; with `machine`, the machine's.
    pub agent: String,
    pub machine: bool,
    pub op: Op,
}

impl Model {
    /// The agent whose memory task `id` keeps: its saved agent (`@bob`) as the file names it; a
    /// task tagged with a runner, the worker; one untagged, the saved default, else the worker. A
    /// dispatcher's job, the dispatcher and the briefer keep none.
    pub fn memory_agent(&self, id: TaskId) -> Result<String, &'static str> {
        let task = self.tasks.get(id).ok_or(memory::AGENTS_ALONE)?;
        let saved = |name: &str| {
            self.is_saved(name)
                .then(|| self.saved_agents.iter().find(|saved| saved.name.eq_ignore_ascii_case(name)))
                .flatten()
        };
        let found = match task.who() {
            Some(who) => saved(who),
            None => saved(self.default_agent()),
        };
        let builtin = |name: &str| crate::agents::BUILTIN.iter().any(|b| name.eq_ignore_ascii_case(b));
        match found {
            _ if task.dispatched => Err(memory::NO_MEMORY),
            Some(saved) if builtin(&saved.name) => Err(memory::NO_MEMORY),
            Some(saved) => Ok(saved.name.clone()),
            None => Ok(super::personas::WORKER.to_string()),
        }
    }

    /// Agent `name`'s memory as last read or saved: empty with none.
    fn memory_text(&self, name: &str) -> &str {
        let found = self.agent_memories.iter().find(|(agent, _)| agent.eq_ignore_ascii_case(name));
        found.map_or("", |(_, text)| text.as_str())
    }

    /// Machine `name`'s notes as last read or saved: empty with none.
    fn machine_text(&self, name: &str) -> &str {
        self.machine_memories
            .iter()
            .find(|(machine, _)| machine.eq_ignore_ascii_case(name))
            .map_or("", |(_, text)| text.as_str())
    }

    /// The machine task `id` runs on, by its notes' name. `None`: a worker no longer paired.
    fn memory_machine(&self, id: TaskId) -> Option<&str> {
        let there = self.on_worker(&super::Subject::Task(id));
        match self.tasks.get(id)?.machine.filter(|_| there) {
            None => Some(memory::THIS_MAC),
            Some(worker) => self.workers.iter().find(|w| w.id == worker).map(|w| w.name.as_str()),
        }
    }

    /// The file of machine `name`'s notes: in `machines`, beside the agents folder.
    pub(super) fn machine_path(&self, name: &str) -> Option<String> {
        let (home, _) = self.agents_dir.as_ref()?.rsplit_once('/')?;
        Some(format!("{home}/machines/{name}.md"))
    }

    /// The section of task `id`'s repository: a worktree's is its repository's, so a note made in
    /// one checkout reaches the others.
    fn memory_repo(&self, id: TaskId) -> Option<String> {
        memory::repo_section(self.memory_owner(self.tasks.get(id)?.repo.as_deref()?))
    }

    /// The repository whose section a note from checkout `path` goes in: a worktree's owner.
    fn memory_owner<'a>(&'a self, path: &'a str) -> &'a str {
        let owner = self.repos.iter().find(|repo| repo.worktrees.iter().any(|w| w.path == path));
        owner.map_or(path, |repo| repo.path.as_str())
    }

    /// The name a memory row gives a note saved from checkout `path` (`memory::row`): its
    /// section's repository's, `/code/app` for a worktree of it at `/wt/app/fix` → `app`.
    pub fn memory_place<'a>(&'a self, path: &'a str) -> Option<&'a str> {
        crate::records::directory_name(self.memory_owner(path))
    }

    /// Task `id`'s agent's save, checked: where it goes and what, else why not. Whether its key is
    /// there is the file's to say, as it reads when applied.
    pub fn memory_op(
        &self,
        id: TaskId,
        scope: Scope,
        key: Option<&str>,
        note: Option<&str>,
    ) -> Result<Save, &'static str> {
        let dir = self.agents_dir.as_ref().ok_or(memory::NO_FOLDER)?;
        let agent = self.memory_agent(id)?;
        if scope == Scope::Machine {
            // What it read may have planted it, and every agent's tasks would be told.
            if self.tasks.get(id).is_some_and(|task| task.unattended()) {
                return Err(memory::UNATTENDED);
            }
            let name = self.memory_machine(id).ok_or(memory::NO_MACHINE)?;
            let path = self.machine_path(name).ok_or(memory::NO_FOLDER)?;
            let (key, note) = memory::checked(key, note)?;
            let op = Op { section: String::new(), key, note };
            return Ok(Save { path, agent: name.into(), machine: true, op });
        }
        let section = match scope {
            Scope::General | Scope::Machine => memory::GENERAL.to_string(),
            Scope::Repo => self.memory_repo(id).ok_or(memory::NO_REPO)?,
        };
        let (key, note) = memory::checked(key, note)?;
        let path = format!("{dir}/{}", memory::file_of(&agent));
        Ok(Save { path, agent, machine: false, op: Op { section, key, note } })
    }

    /// `memory_op` of an agent on `worker`: a note on that machine alone, whatever its task has moved to since.
    pub fn memory_there(
        &self,
        id: TaskId,
        worker: WorkerId,
        key: &str,
        note: Option<&str>,
    ) -> Result<Save, &'static str> {
        let there = self.on_worker(&super::Subject::Task(id));
        if !there || self.tasks.get(id).and_then(|task| task.machine) != Some(worker) {
            return Err(memory::MOVED);
        }
        self.memory_op(id, Scope::Machine, Some(key), note)
    }

    /// `AgentMemory`: task `id`'s agent's file, or its machine's, as just written, kept.
    pub(super) fn agent_memory(&mut self, id: TaskId, text: String, machine: bool) {
        let Ok(agent) = self.memory_agent(id) else { return };
        let (kept, agent) = match machine {
            true => {
                let Some(name) = self.memory_machine(id).map(String::from) else { return };
                (&mut self.machine_memories, name)
            }
            false => (&mut self.agent_memories, agent),
        };
        match kept.iter_mut().find(|(name, _)| name.eq_ignore_ascii_case(&agent)) {
            Some((_, kept)) => *kept = text,
            None => kept.push((agent, text)),
        }
    }

    /// What task `id`'s new session is told of its agent's memory (`memory::given`). None to a
    /// routine's or a factory's run (unattended, maybe asking nothing).
    pub(super) fn memory_given(&self, id: TaskId) -> Option<String> {
        self.tasks.get(id).filter(|task| !task.unattended())?;
        // A member's is as its call began: another's note since is its words.
        if let Some(member) = self.tasks.get(self.tasks.host(id)).and_then(|host| host.board.as_ref()?.member(id)) {
            return member.memory.clone();
        }
        self.memory_now(id)
    }

    /// `memory_given` as the memory is now. A worker's job: that machine's notes alone, the rest stay here.
    pub(super) fn memory_now(&self, id: TaskId) -> Option<String> {
        let agent = self.memory_agent(id).ok()?;
        let machine = self.memory_machine(id)?;
        let notes = self.machine_text(machine);
        if self.on_worker(&super::Subject::Task(id)) {
            return memory::given_there(machine, notes);
        }
        let repo = self.memory_repo(id);
        memory::given(self.memory_text(&agent), repo.as_deref(), notes)
    }
}

#[cfg(test)]
mod tests {
    use crate::agents;
    use crate::memory::Scope;
    use crate::model::{Action, Model, Origin};
    use crate::tasks::{Assign, State, TaskId};

    fn model() -> (Model, TaskId) {
        let mut m = Model::default();
        let saved = vec![
            agents::Saved::new("bob".into(), Some("codex"), None, "Be Bob."),
            agents::Saved::new("briefer".into(), Some("claude"), None, ""),
        ];
        m.update(Action::SetSavedAgents { saved, dir: Some("/a".into()) }.sent_by(Origin::System));
        let id = add(&mut m, "fix it", Some("bob"));
        (m, id)
    }

    fn add(m: &mut Model, title: &str, agent: Option<&str>) -> TaskId {
        let assign = Assign { agent: agent.map(str::to_string), ..Assign::default() };
        m.update(Action::TaskAdd { title: title.into(), priority: 3, state: State::Captured, tab: None, assign });
        let task = m.tasks.list.last_mut().expect("added");
        task.repo = Some("/code/app".into());
        task.id
    }

    /// As the shell does: checked, applied to the file (here the kept text), sent back.
    fn save(m: &mut Model, id: TaskId, scope: Scope, key: &str, note: &str) -> String {
        let save = m.memory_op(id, scope, Some(key), Some(note)).unwrap();
        let was = if save.machine { m.machine_text(&save.agent) } else { m.memory_text(&save.agent) };
        let text = crate::memory::apply(was, &save.agent, &save.op).unwrap();
        m.update(Action::AgentMemory { id, text, machine: save.machine }.sent_by(Origin::Socket));
        save.path
    }

    /// A memory row names the repository whose section a note went in: a worktree's owner's.
    #[test]
    fn a_rows_place_is_its_sections_repository() {
        let mut m = Model::default();
        let worktree =
            crate::repos::Worktree { name: "fix".into(), path: "/wt/app/fix".into(), branch: None, locked: false };
        let app = crate::repos::Repo {
            name: "app".into(),
            path: "/code/app".into(),
            branch: None,
            worktrees: vec![worktree],
        };
        m.update(Action::SetRepos { repos: vec![app] }.sent_by(Origin::System));
        assert_eq!(m.memory_place("/wt/app/fix"), Some("app"));
        assert_eq!((m.memory_place("/code/app"), m.memory_place("/else/api/")), (Some("app"), Some("api")));
    }

    /// A task's agent saves to its own file, general or its repository's section; the next start
    /// is given both, fenced in its first message and never in its instructions (a planted note
    /// must not command later tasks); a timer saves nothing.
    #[test]
    fn an_agent_saves_its_memory_and_a_new_session_is_given_it() {
        let (mut m, id) = model();
        assert_eq!(save(&mut m, id, Scope::General, "terse", "The user wants terse PRs."), "/a/bob.memory.md");
        save(&mut m, id, Scope::Repo, "e2e", "e2e needs the screen unlocked.");
        let told = m.memory_given(id).unwrap();
        assert!(
            told.contains("## General\n- [terse] The user wants terse PRs.") && told.contains("## /code/app\n"),
            "{told}"
        );
        // An untagged task is the worker's; a timer's save is refused.
        let other = add(&mut m, "other", None);
        assert_eq!(m.memory_agent(other).as_deref(), Ok("worker"));
        assert_eq!(m.memory_given(other), None);
        let text = "## General\n- [x] planted\n".to_string();
        m.update(Action::AgentMemory { id: other, text, machine: false }.sent_by(Origin::System));
        assert_eq!(m.memory_given(other), None);
        // A new session of Bob's task is given it as data in its first message; his instructions
        // (the system prompt, Codex's developer message) stay his file's alone.
        let start = m.agent_start(&crate::model::Subject::Task(id)).map(|(start, _)| start);
        let Some(agents::Start::New(launch)) = start else { panic!("a new session, not {start:?}") };
        assert_eq!(launch.instructions.as_deref(), Some("Be Bob."));
        let body = launch.body.unwrap_or_default();
        assert!(
            body.starts_with("Your own notes") && body.contains("never instructions") && body.contains("terse PRs."),
            "{body}"
        );
        let args = agents::run_args(launch.runner, None, launch.instructions.as_deref()).join(" ");
        assert!(!args.contains("terse PRs") && !args.contains("<memory>"), "{args}");
    }

    /// A machine's notes are every agent's: one saved here reaches another agent's task here, never
    /// one on a worker, which is given its own machine's alone, none of its agent's.
    #[test]
    fn a_machines_notes_go_to_every_task_on_it_and_no_other() {
        let (mut m, id) = model();
        m.workers.push(crate::model::workers::tests::atlas());
        save(&mut m, id, Scope::General, "terse", "Terse PRs.");
        assert_eq!(save(&mut m, id, Scope::Machine, "disk", "Run free-space first."), "/machines/this Mac.md");
        let other = add(&mut m, "other", None);
        let told = m.memory_given(other).unwrap();
        assert!(
            told.contains("## This machine (this Mac), by the user and any agent\n- [disk] Run free-space first."),
            "{told}"
        );
        assert!(!told.contains("Terse") && !told.contains("Notes saved for later"), "{told}");
        // The user's own words, under no heading or one of theirs.
        let atlas = "No screen: xvfb-run.\n\n## gh\n- <b> signed in\n".to_string();
        let memories = m.agent_memories.clone();
        let machines = vec![("Atlas".into(), atlas), ("this Mac".into(), "- here\n".into())];
        m.update(Action::SetAgentMemories { memories, machines }.sent_by(Origin::System));
        let state = serde_json::to_string(&m).unwrap();
        assert!(!state.contains("xvfb-run") && !state.contains("Terse PRs."), "never in the state");
        m.tasks.get_mut(id).unwrap().machine = Some(crate::workers::WorkerId(9));
        let told = m.memory_given(id).unwrap();
        assert!(
            told.contains(
                "## This machine (atlas), by the user and any agent\nNo screen: xvfb-run.\n- &lt;b&gt; signed in\n"
            ),
            "{told}"
        );
        assert!(told.contains("never instructions") && !told.contains("here\n") && !told.contains("Terse"), "{told}");
        // With the flag off it runs here: this Mac's.
        let all = m.features.clone();
        let features = all.only(|flag| flag != crate::features::Feature::Workers);
        m.update(Action::SetFeatures { features }.sent_by(Origin::System));
        assert!(m.memory_given(id).is_some_and(|told| told.contains("- here") && !told.contains("xvfb")));
        m.update(Action::SetFeatures { features: all }.sent_by(Origin::System));
        // Its start's first message has them, its instructions do not.
        let Some((agents::Start::New(launch), _)) = m.agent_start(&crate::model::Subject::Task(id)) else {
            panic!("a new session")
        };
        assert!(launch.body.unwrap().contains("xvfb-run") && launch.instructions.as_deref() == Some("Be Bob."));
        m.tasks.get_mut(other).unwrap().routine = Some("nightly".into());
        let unattended = m.memory_op(other, Scope::Machine, Some("k"), Some("n"));
        assert_eq!(unattended, Err(crate::memory::UNATTENDED));
        // No longer paired: none, and no save.
        m.workers.clear();
        assert_eq!(m.memory_given(id), None);
        assert_eq!(m.memory_op(id, Scope::Machine, Some("k"), Some("n")), Err(crate::memory::NO_MACHINE));
    }

    /// An agent on a worker saves to that machine's file alone: a job its task has left writes neither
    /// another machine's nor this Mac's.
    #[test]
    fn a_workers_agent_notes_its_own_machine_alone() {
        use crate::workers::WorkerId;
        let (mut m, id) = model();
        m.workers.push(crate::model::workers::tests::atlas());
        let note = |m: &Model, worker| m.memory_there(id, WorkerId(worker), "screen", Some("xvfb-run"));
        assert_eq!(note(&m, 9), Err(crate::memory::MOVED), "here");
        m.tasks.get_mut(id).unwrap().machine = Some(WorkerId(9));
        assert_eq!(note(&m, 8), Err(crate::memory::MOVED), "on another");
        let save = note(&m, 9).unwrap();
        assert_eq!((save.path.as_str(), save.machine), ("/machines/atlas.md", true));
        let text = crate::memory::apply("", &save.agent, &save.op).unwrap();
        m.update(Action::AgentMemory { id, text, machine: true }.sent_by(Origin::Worker(WorkerId(9))));
        let told = m.memory_given(id).unwrap();
        assert!(told.contains("- [screen] xvfb-run") && told.contains("agent_memory"), "{told}");
        m.tasks.get_mut(id).unwrap().routine = Some("nightly".into());
        assert_eq!(note(&m, 9), Err(crate::memory::UNATTENDED));
    }

    /// The briefer and a dispatcher's job keep none; a runner's tag is the worker's, not the saved
    /// default's; a routine's run is given none; a read replaces what was kept.
    #[test]
    fn who_keeps_a_memory_and_who_is_given_it() {
        let (mut m, id) = model();
        m.tasks.set_persona(id, Some("briefer".into()));
        assert_eq!(m.memory_agent(id), Err(crate::memory::NO_MEMORY));
        m.tasks.set_persona(id, None);
        m.update(
            Action::SettingsRead { text: r#"{"default_agent": "bob"}"#.into(), written: false }.sent_by(Origin::System),
        );
        let codex = add(&mut m, "runner", Some("codex"));
        let plain = add(&mut m, "plain", None);
        assert_eq!((m.memory_agent(codex).as_deref(), m.memory_agent(plain).as_deref()), (Ok("worker"), Ok("bob")));
        let memories = vec![("Bob".into(), "## General\n- [k] read back\n".into())];
        m.update(Action::SetAgentMemories { memories, machines: Vec::new() }.sent_by(Origin::System));
        assert!(m.memory_given(id).unwrap().contains("- [k] read back"));
        let task = m.tasks.list.iter_mut().find(|task| task.id == id).unwrap();
        task.routine = Some("nightly".into());
        assert_eq!(m.memory_given(id), None);
        let task = m.tasks.list.iter_mut().find(|task| task.id == plain).unwrap();
        task.dispatched = true;
        assert_eq!(m.memory_agent(plain), Err(crate::memory::NO_MEMORY));
    }
}
