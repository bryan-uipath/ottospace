//! The paired workers and each task's machine (`workers` flag; `crate::workers`).

use super::{Action, Effect, Model, TasksView};
use crate::clone::Standing;
use crate::compose::Draft;
use crate::hosts::{Ask as HostAsk, Gh, HostId, Login, Stage, Step, VarsDo};
use crate::runner::RunnerId;
use crate::talk::Subject;
use crate::tasks::{MAX_TAG, TaskId, TaskRow};
use crate::workers::{
    self, Ask, Choice, Disk, Link, Listed, ListedTask, Os, PairStep, Pairing, Said, Worker, WorkerId,
};

impl Model {
    /// A row the user opened stays open while its worker is still here (a restore, a re-pair).
    fn prune_open(&mut self) {
        let here: Vec<WorkerId> = self.workers.iter().map(|w| w.id).collect();
        self.machines_open.retain(|id| here.contains(id));
        self.machine_repos_open.retain(|(id, _)| here.contains(id));
        self.trees.retain(|id, _| here.contains(id));
    }

    /// A worker's, or the user's, action on the list or a task's machine.
    pub(crate) fn worker_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::WorkerPaired { worker } => self.add_worker(worker),
            Action::WorkersRestore { workers, jobs } => {
                self.workers.clear();
                self.workers_read = true;
                workers.into_iter().for_each(|w| self.add_worker(w));
                for (task, job) in jobs {
                    self.keep_job(task, Some(job));
                }
                self.prune_open();
                self.resume_jobs(effects);
            }
            // The code field takes the keyboard: the section's, as list mode's.
            Action::MachinesPair => {
                self.end_pairing(effects);
                self.pairing = Some(Pairing::Code { error: None });
                if self.sidebar() == Some(crate::model::Section::Machines) {
                    self.leave(effects);
                    self.list = Some(0);
                }
            }
            Action::MachinesPairCancel => {
                self.end_pairing(effects);
                self.pairing = None;
            }
            Action::MachinesPairConfirm => match self.pairing.take() {
                Some(Pairing::Compare { peer, allowed: true, .. }) => {
                    self.pairing = Some(Pairing::Confirmed { peer });
                    effects.push(Effect::WorkerPairConfirm);
                }
                other => self.pairing = other,
            },
            Action::MachinesPairing { pair } => self.pair_step(pair),
            // Held once the file is read again: the pane, the state and the listener agree.
            Action::MachinesReach { interface, on } => {
                if let Some(interfaces) = workers::reach(&self.workers_reach.interfaces, &interface, on) {
                    effects.push(Effect::SaveWorkersInterfaces { interfaces });
                }
            }
            Action::HostsRead { provider } => {
                let Some(by) = self.workers_reach.providers.get(&provider).cloned() else { return };
                self.hosts.unmade.remove(&provider);
                let listing = self.hosts.of.entry(provider.clone()).or_default();
                if !listing.reading {
                    listing.why = None;
                    self.read_hosts(provider, by.into(), effects);
                }
            }
            Action::HostsSaid { provider, by, result } => {
                // Its provider changed or gone meanwhile: another's machines, never this one's.
                if self.workers_reach.providers.get(&provider) != Some(&*by) {
                    return;
                }
                let Some(listing) = self.hosts.of.get_mut(&provider).filter(|l| l.reading) else { return };
                listing.reading = false;
                if std::mem::take(&mut listing.again) {
                    return self.read_hosts(provider, by, effects);
                }
                match result {
                    Ok(list) => (listing.list, listing.why) = (Some(list), None),
                    Err(why) => listing.why = Some(why),
                }
                self.host_gone(&provider, effects);
                // Asked again at each Refresh: a sign-in ends (Claude's in about four weeks).
                let listed = self.hosts.of.get(&provider).and_then(|l| l.list.as_ref()).into_iter().flatten();
                let set_up = listed.filter(|h| h.ready && self.host_worker(&h.id).is_some());
                let set_up: Vec<HostId> = set_up.map(|h| h.id.clone()).collect();
                set_up.into_iter().for_each(|host| self.ask_signed(host, effects));
            }
            Action::HostAsk { ask } => {
                self.hosts.asked = ask.filter(|ask| self.host_asks(ask) && self.host_may(ask));
            }
            Action::HostDo { ask } if !self.host_asks(&ask) && self.host_may(&ask) => self.host_do(ask, effects),
            // Only what the confirm on show says.
            Action::HostDo { ask } => {
                if self.hosts.asked.as_ref() == Some(&ask) && self.host_may(&ask) {
                    self.hosts.asked = None;
                    self.host_do(ask, effects);
                }
            }
            Action::HostDone { ask, result } => {
                let (provider, listed) = match ask {
                    HostAsk::Create(provider) if self.hosts.making.remove(&provider) => {
                        self.hosts.unmade.extend(result.err().map(|why| (provider.clone(), why)));
                        let listed = self.hosts.of.contains_key(&provider);
                        (provider, listed)
                    }
                    HostAsk::Delete(host) if self.hosts.deleting.as_ref() == Some(&host) => {
                        self.hosts.ended = Some(result);
                        (host.provider, true)
                    }
                    HostAsk::Access(host, ..) if self.hosts.granting.take_if(|at| *at == host).is_some() => {
                        // Its new greeting says what it allows now.
                        self.hosts.failed = result.err().map(|why| (host, format!("Access not changed: {why}")));
                        return;
                    }
                    HostAsk::Editor(host) if self.hosts.opening.take_if(|at| *at == host).is_some() => {
                        // Well: what another machine's row says of its own stays.
                        if let Err(why) = result {
                            self.hosts.failed = Some((host, format!("Editor not opened: {why}")));
                        }
                        return;
                    }
                    _ => return,
                };
                // Well or not, the list says what is there now; a making's only where one is on show (the
                // settings may have changed). None to read: a deleted one's worker is the user's to remove.
                let on = self.features.on(crate::features::Feature::Workers);
                match self.workers_reach.providers.get(&provider).filter(|_| on).cloned() {
                    Some(by) if listed => self.read_hosts(provider, by.into(), effects),
                    Some(_) => {}
                    None if self.hosts.ended.take().is_some() => self.hosts.deleting = None,
                    None => {}
                }
            }
            Action::HostSignIn { host, login } => self.sign_in(host, login, effects),
            Action::HostShell { host } => self.host_shell(host, effects),
            // Its machine has no browser: the page opens on this Mac, its code ready to paste.
            Action::HostSignCode { pane, code } => {
                let Some(s) = self.hosts.signing.as_mut().filter(|s| s.pane == pane && !s.failed) else { return };
                match code {
                    // No good any more.
                    None => (s.code, s.failed) = (None, true),
                    Some(code) if s.login == Login::GitHub && s.code.is_none() && crate::hosts::is_code(&code) => {
                        s.code = Some(code.clone());
                        effects.push(Effect::CopyText { text: code });
                        effects.push(Effect::OpenWeb { url: crate::hosts::DEVICE_PAGE.into() });
                        let text = "GitHub's code is copied: paste it on the page opened".into();
                        effects.push(Effect::Told { text });
                    }
                    Some(_) => {}
                }
            }
            Action::HostVars { host, does } => self.host_vars(host, does, effects),
            Action::HostVarsClose => self.hosts.vars = None,
            Action::HostVarsSaid { ask, result } => self.host_vars_said(ask, result),
            Action::TreesSaid { worker, list, why } => self.trees_said(worker, list, why, effects),
            Action::HostSignHelp { copy } => match self.hosts.signing.as_ref().and_then(|s| s.code.clone()) {
                Some(text) if copy => {
                    effects.push(Effect::CopyText { text });
                    effects.push(Effect::Told { text: "GitHub's code is copied".into() });
                }
                Some(_) => effects.push(Effect::OpenWeb { url: crate::hosts::DEVICE_PAGE.into() }),
                None => {}
            },
            Action::MachineNewTask { worker } => self.machine_new_task(worker, effects),
            Action::HostClone { host } => {
                if self.host_adds(&host) {
                    self.leave(effects);
                    self.list = None;
                    let mut dialog = crate::clone::Dialog::new(Default::default());
                    dialog.on = Some(host);
                    self.clone = Some(dialog);
                    effects.push(Effect::HostOffers);
                }
            }
            Action::HostOffers { mut remotes } => {
                let at = self.clone_at();
                let Some(dialog) = self.clone.as_mut().filter(|dialog| dialog.on.is_some()) else { return };
                remotes.sort_by_cached_key(|r| r.slug().to_lowercase());
                remotes.dedup_by(|a, b| a.is(b));
                dialog.offers = remotes;
                self.clone_keep(at);
            }
            Action::HostUnclone { host, remote } => {
                // The first is on its way: only one waiting is taken off.
                let first = self.hosts.clones.first().is_some_and(|r| r.is(&remote));
                if !first && self.hosts.cloning.as_ref() == Some(&host) {
                    self.hosts.clones.retain(|r| !r.is(&remote));
                }
            }
            Action::HostCloneSaid { host, remote, line } => {
                // A line late from the clone before says nothing of this one.
                let now = self.hosts.clones.first().is_some_and(|r| r.is(&remote));
                if now && self.hosts.cloning.as_ref() == Some(&host) {
                    let said = &mut self.hosts.clone_said;
                    if let Some(command) = line.strip_prefix(crate::clone::RAN) {
                        said.command = crate::clone::one_line(command);
                    } else if let Some(at) = line.strip_prefix(crate::clone::AT) {
                        said.line = crate::clone::one_line(at);
                    }
                }
            }
            Action::HostCloned { host, result } => {
                if self.hosts.cloning.as_ref() != Some(&host) {
                    return;
                }
                let at = self.clone_at();
                let name = self.hosts.clones.first().map_or(String::new(), |r| r.name.clone());
                match &result {
                    // Its worker removed meanwhile: no row of its to say it on.
                    Ok(()) if self.host_worker(&host).is_none() => {}
                    // Another machine's went as this one's first began.
                    Ok(()) => self.hosts.cloned.get_or_insert_with(|| (host.clone(), Vec::new())).1.push(name),
                    Err(why) => self.hosts.not_cloned(host.clone(), &name, why),
                }
                // Whether it can still clone is asked with none on its way.
                self.hosts.cloning = None;
                let able = self.host_clones(&host);
                self.hosts.cloning = Some(host.clone());
                if !able {
                    self.hosts.drop_waiting("that machine cannot clone now");
                }
                self.hosts.clones.drain(..1.min(self.hosts.clones.len()));
                self.hosts.clone_said = Default::default();
                let next = self.hosts.clones.first().cloned();
                if next.is_none() {
                    self.hosts.cloning = None;
                }
                self.clone_keep(at);
                effects.push(match (next, &self.hosts.unclonable) {
                    (Some(remote), _) => Effect::HostClone { host, remote },
                    (None, Some((at, _))) if *at == host => {
                        Effect::Failed { text: "A clone failed there: its row in Machines says why".into() }
                    }
                    (None, _) => Effect::Told { text: "Cloned there: a task for it can run on that machine".into() },
                });
            }
            Action::HostSigned { host, ask, runners, github } => {
                // Not asked, or asked again since (its commands changed: none kept): an old answer. None said:
                // what is known stays.
                let Some(last) = self.hosts.signed.get_mut(&host).filter(|last| last.ask == ask) else { return };
                let (was, had) = (last.github, last.runners.clone());
                for (runner, said) in &runners {
                    match said {
                        Some(yes) => last.runners.insert(*runner, *yes),
                        None => last.runners.remove(runner),
                    };
                }
                last.github = github.or(was);
                // Its terminal is gone: the user hears that it worked.
                let mut told = |text: &str| effects.push(Effect::Told { text: text.into() });
                for (runner, _) in
                    runners.into_iter().filter(|(r, yes)| *yes == Some(true) && had.get(r) == Some(&false))
                {
                    told(&format!("{} is signed in there: tasks can run", Login::Runner(runner).name()));
                }
                if (was, github) == (Some(Gh::Out), Some(Gh::In)) {
                    told("GitHub is signed in there: your private repositories clone too");
                }
            }
            Action::HostStepped { host, step } => {
                if self.hosts.connecting.as_ref().is_none_or(|(id, _)| *id != host) {
                    return;
                }
                self.hosts.connecting = None;
                match step {
                    Step::At(stage) => self.hosts.connecting = Some((host, stage)),
                    Step::Failed { why } => self.hosts.failed = Some((host, format!("Not connected: {why}"))),
                    // Set up again: the same key and pairing, its row stays (its link may be up already).
                    // Another key (its worker's home was lost): the worker it was is removed.
                    Step::Joined { worker } => {
                        let was = |w: &&Worker| w.host.is_some() && w.host == worker.host && w.id != worker.id;
                        let gone: Vec<WorkerId> = self.workers.iter().filter(was).map(|w| w.id).collect();
                        gone.into_iter().for_each(|id| self.remove_worker(id, effects));
                        match self.workers.iter_mut().find(|w| w.id == worker.id) {
                            Some(w) => w.host = worker.host,
                            None => self.add_worker(worker),
                        }
                        self.ask_signed(host, effects);
                        self.prune_open();
                    }
                }
            }
            Action::MachineOpen { worker } => {
                if self.machines_open.contains(&worker) {
                    self.machines_open.retain(|w| *w != worker);
                } else if self.workers.iter().any(|w| w.id == worker) {
                    self.machines_open.push(worker);
                    self.read_trees(worker, effects);
                }
            }
            Action::MachineRepos { worker, repo } => self.fold_repo(worker, repo),
            // Its tasks not yet started run here again: none waits for a worker that is gone. Their
            // alias stays: the repository the user named.
            Action::WorkerSaid { worker, said } => {
                let Some(w) = self.workers.iter_mut().find(|w| w.id == worker) else { return };
                match said {
                    // A new link: the old vitals are of before. Its aliases as a `>` tag can name them.
                    Said::Hello {
                        os,
                        arch,
                        runners,
                        aliases,
                        policy_rev,
                        offline_limit,
                        moves,
                        gives,
                        limits,
                        access,
                        levels,
                        raises,
                    } => {
                        (w.access, w.levels, w.raises) = (access, levels, raises);
                        let full = w.full();
                        w.folders = aliases.len();
                        let aliases = aliases
                            .into_iter()
                            .filter(|a| crate::compose::taggable('>', a) && a.chars().count() <= MAX_TAG);
                        let aliases = aliases.take(workers::MAX_ALIASES).collect();
                        (w.os, w.arch, w.runners, w.aliases, w.policy_rev) = (os, arch, runners, aliases, policy_rev);
                        (w.offline_limit, w.moves, w.gives, w.limits) = (offline_limit, moves, gives, limits);
                        (w.link, w.vitals) = (Link::Up, None);
                        let host = w.host.clone();
                        let there = |t: &crate::tasks::Task| t.machine == Some(worker);
                        for chat in &mut self.chats {
                            if chat.subject.task().and_then(|id| self.tasks.get(id)).is_some_and(there) {
                                chat.transcript.limits.relinked();
                            }
                        }
                        // One picked before it said it gives all of itself.
                        let waits = |t: &&crate::tasks::Task| {
                            there(t) && t.undone() && t.alias.is_none() && t.job.is_none() && t.started_at.is_none()
                        };
                        let waiting: Vec<TaskId> = self.tasks.list.iter().filter(waits).map(|t| t.id).collect();
                        for id in waiting.into_iter().filter(|_| full) {
                            self.keep_alias(id);
                        }
                        // Its row offers the sign-ins missing there, with no listing.
                        if let Some(host) = host {
                            self.ask_signed(host, effects);
                        }
                        self.trees_lost(worker);
                        self.read_trees(worker, effects);
                    }
                    // A disk of no size is none said; never more free than its size.
                    Said::Vitals(vitals) => {
                        let disk =
                            vitals.disk.filter(|(_, total)| *total > 0).map(|(free, total)| (free.min(total), total));
                        // Memory likewise: never more used than there is.
                        let ram =
                            vitals.ram.filter(|(_, total)| *total > 0).map(|(used, total)| (used.min(total), total));
                        let cores = vitals.cores.iter().take(crate::load::MAX_CORES).map(|c| *c.min(&100)).collect();
                        w.vitals = Some(workers::Vitals { disk, ram, cores, ..vitals });
                    }
                }
            }
            Action::WorkerLost { worker, at } => {
                if let Some(w) = self.workers.iter_mut().find(|w| w.id == worker && w.link == Link::Up) {
                    w.link = Link::Lost { since: at };
                    self.trees_lost(worker);
                }
            }
            Action::TaskJob { task, job } => {
                self.move_landed(task, job.as_ref(), effects);
                self.keep_job(task, job);
                self.trees_moved(task, effects);
            }
            // The worker cannot have it: dropped there, and it runs here, once its worker's
            // conversation has ended.
            Action::RunHere { task } if self.run_here(task) => {
                self.tasks.set_machine(task, None);
                // It never ran there: not started, so what its start uses is the user's to change again.
                if let Some(task) = self.tasks.get_mut(task).filter(|t| t.session.is_none() && t.work.is_empty()) {
                    task.started_at = None;
                }
                effects.push(Effect::WorkerJobDrop(task));
                match self.agent_runs(&Subject::Task(task)) {
                    true => self.runs_here.push(task),
                    false => self.start_back(task, effects),
                }
            }
            Action::RunHere { .. } => {}
            Action::TaskMove { task, to } => drop(self.task_move(task, to, effects)),
            Action::WorkSent { task, sent } => self.work_sent(task, sent, effects),
            Action::TaskBack { task } => self.task_back(task, effects),
            Action::WorkBack { task, back } => self.work_back(task, back, effects),
            Action::TaskMachine { task, machine } => {
                let paired = machine.is_none_or(|id| self.workers.iter().any(|w| w.id == id));
                if paired && !machine.is_some_and(|id| self.leaving(id)) && !self.task_started(task) {
                    self.tasks.set_machine(task, machine);
                    self.keep_alias(task);
                }
            }
            // A chip, nothing moved: only on a task still here, not started.
            Action::TaskSuggest { task, machine } => {
                let here = self.tasks.get(task).is_some_and(|t| t.machine.is_none() && t.undone());
                if here && !self.task_started(task) && self.workers.iter().any(|w| w.id == machine) {
                    self.tasks.set_suggested(task, Some(machine));
                }
            }
            Action::AskRouted { route } => self.ask_filed(route, effects),
            _ => {}
        }
    }

    /// A task moved to a worker names its folder by the alias the worker grants: its repository's
    /// name (a worktree's: its repository's), as a tagged line's does (`file_titled`). Back here,
    /// a repository this Mac has needs none. In no folder: the worker's home, if it gives all of itself.
    pub(super) fn keep_alias(&mut self, task: TaskId) {
        let Some(t) = self.tasks.get(task) else { return };
        let home = t.alias.as_deref() == Some(workers::HOME_ALIAS);
        if home || (t.machine.is_none() && t.repo.is_some()) {
            self.tasks.set_alias(task, None);
        }
        let Some(t) = self.tasks.get(task).filter(|t| t.machine.is_some() && t.alias.is_none()) else { return };
        let agent = t.agent.as_deref().or(t.persona.as_deref());
        let full = self.workers.iter().any(|w| Some(w.id) == t.machine && self.gives_home(w, agent));
        let name = t.repo.as_deref().and_then(|path| self.repo_name(path));
        let alias = name.map(|name| self.repo_of(&name).map_or(name.clone(), str::to_string));
        // Never for one that names a folder not found.
        let full = full && t.dir().is_none() && not_found(&t.title).is_none();
        let alias = alias.or_else(|| full.then(|| workers::HOME_ALIAS.to_string()));
        self.tasks.set_alias(task, alias);
    }

    /// The chip of an unstarted task an agent suggested a worker for (`workers` flag): that
    /// worker, and whether the user picked it. None once it started or with no suggestion.
    pub fn machine_chip(&self, task: TaskId) -> Option<(WorkerId, String, bool)> {
        let t = self.tasks.get(task).filter(|t| t.undone() && t.session.is_none())?;
        let id = t.suggested.filter(|_| self.features.on(crate::features::Feature::Workers))?;
        let w = self.workers.iter().find(|w| w.id == id)?;
        (!self.task_started(task)).then(|| (id, w.name.clone(), t.machine == Some(id)))
    }

    /// The task the last `TaskFromLine` filed, if it filed one.
    pub fn line_filed(&self) -> Option<crate::tasks::TaskId> {
        self.line_filed
    }

    /// The worker named `name` a task of `line` may be suggested for, or why not: the flag on, a
    /// paired worker that takes it (`worker_takes`). `known`: the names read for filing it.
    pub fn suggest_check(&self, line: &str, name: &str, known: &crate::compose::Known) -> Result<WorkerId, String> {
        if !self.features.on(crate::features::Feature::Workers) {
            return Err(workers::NO_WORKERS.into());
        }
        let w = self.worker_named(name).ok_or_else(|| format!("no machine named {name}: see `machines`"))?;
        let draft = self.draft_knowing(line, known, true);
        if let Some(name) = not_found(&draft.title).filter(|_| draft.repo.is_none()) {
            return Err(format!("{} has no {name}", w.name));
        }
        self.worker_takes(w, draft.repo.as_deref(), draft.agent.as_deref()).map(|()| w.id)
    }

    /// Whether `w` can take a task in repository `repo` (by name: a worktree's is its
    /// repository's alias) for `agent`, or why not: online, its runner, the alias (`workers::unfit`).
    pub(crate) fn worker_takes(&self, w: &Worker, repo: Option<&str>, agent: Option<&str>) -> Result<(), String> {
        if w.link != Link::Up {
            return Err(format!("{} is {}", w.name, w.state(self.now).word()));
        }
        if self.leaving(w.id) {
            return Err(format!("{} is being deleted", w.name));
        }
        let alias = repo.map(|name| self.alias_there(w, name));
        let ask = Ask { runner: self.agent_runner(agent), alias, ..Ask::default() };
        if let Some(why) = workers::unfit(w, &ask) {
            return Err(format!("{} {why}", w.name));
        }
        self.signed_out(w, ask.runner).map_or(Ok(()), Err)
    }

    /// Why a task for `runner` would only end on `w`: signed out there, as last asked. A lent sign-in may be
    /// renewed there unseen: that one is let try.
    fn signed_out(&self, w: &Worker, runner: Option<RunnerId>) -> Option<String> {
        let runner = runner.unwrap_or(RunnerId::DEFAULT);
        let signed = self.hosts.signed.get(w.host.as_ref()?)?;
        let own = runner.spec().confined.is_some_and(|c| c.sign_in.lent.is_none());
        let login = Login::Runner(runner);
        (own && signed.runners.get(&runner) == Some(&false)).then(|| {
            format!("{} is not signed in to {}: {}… in Machines, or Refresh", w.name, login.name(), login.title())
        })
    }

    /// Whether *Run here* is offered for a worker's task not done, in a folder this Mac has: its
    /// job's `Start` never written (none kept: the shell writes one only once kept), or the worker
    /// refused it (plan §7). A lost `Accepted` never means two runs.
    pub fn run_here(&self, task: TaskId) -> bool {
        let Some(t) = self.tasks.get(task).filter(|t| t.machine.is_some() && t.undone() && t.dir().is_some()) else {
            return false;
        };
        // Its work on its way back: lost if it began here without it.
        if self.move_holds(task) {
            return false;
        }
        match &t.job {
            Some(j) if j.stage != crate::workers::JobState::Ended => j.stage.not_there() && !j.stopped,
            _ => t.started_at.is_some() && !self.agent_runs(&Subject::Task(task)),
        }
    }

    /// A task starts now: taken from its worker to this Mac (its new worktree made first, if one
    /// was chosen), or its kept job taken up again.
    pub(super) fn start_now(&mut self, task: TaskId, effects: &mut Vec<Effect>) {
        if self.chosen_worktree(task, effects) {
            return;
        }
        let subject = Subject::Task(task);
        let brief = self.tasks.get(task).and_then(|t| t.materials_dir().map(str::to_string));
        if let Some(start) = self.agent_start(&subject) {
            self.launch(subject, start, brief, effects);
        }
    }

    /// Kept only on a task that still names the job's worker.
    fn keep_job(&mut self, task: TaskId, job: Option<crate::workers::Job>) {
        let machine = self.tasks.get(task).and_then(|t| t.machine);
        if machine.is_some() && job.as_ref().is_none_or(|j| Some(j.worker) == machine) {
            self.tasks.set_job(task, job);
        }
    }

    /// Kept jobs of tasks not done taken up again once their workers are listed (after a quit):
    /// each one's `Start` goes out again, or it is followed again, under the same job id. One the
    /// user stopped is not: its worker's lease ends it.
    fn resume_jobs(&mut self, effects: &mut Vec<Effect>) {
        let kept: Vec<TaskId> = (self.tasks.all())
            .filter(|t| t.undone() && t.job.as_ref().is_some_and(crate::workers::Job::resumes))
            .filter(|t| t.machine.is_some_and(|m| self.workers.iter().any(|w| w.id == m)))
            .map(|t| t.id)
            .collect();
        for task in kept {
            if !self.agent_runs(&Subject::Task(task)) {
                self.start_now(task, effects);
            }
        }
    }

    /// Its job ran on its machine before this run, its turn over by then: taken up again, it rests. What came since
    /// the quit is replayed, and moves it on.
    pub(super) fn rests_there(&self, task: TaskId) -> bool {
        let Some(task) = self.tasks.get(task).filter(|task| task.machine.is_some()) else { return false };
        let ran = task.job.as_ref().is_some_and(|job| job.stage == crate::workers::JobState::Running);
        ran && matches!(task.state, crate::tasks::State::NeedsYou | crate::tasks::State::Parked)
    }

    /// The `machines` tool's list (`workers` flag): this Mac first, its load `here` as the status
    /// bar read it, then each paired worker. Refused with the flag off.
    pub fn machines_listed(&self, now: u64, here: &crate::status_bar::Usage) -> Result<Vec<Listed>, &'static str> {
        if !self.features.on(crate::features::Feature::Workers) {
            return Err(workers::NO_WORKERS);
        }
        Ok(self.machines(now, here))
    }

    /// This Mac first, then each paired worker, the flag on or off.
    pub(super) fn machines(&self, now: u64, here: &crate::status_bar::Usage) -> Vec<Listed> {
        let listed = |t: &crate::tasks::Task| ListedTask { id: t.id, title: t.title.clone() };
        let disk = |d: Option<(u64, u64)>| {
            d.filter(|(_, total)| *total > 0).map(|(free, total)| Disk { free: free.min(total), total })
        };
        let ram = |(used, total): (u64, u64)| workers::Ram { used, total };
        let runs_here = |t: &&crate::tasks::Task| t.machine.is_none() && self.agent_runs(&Subject::Task(t.id));
        let mine: Vec<ListedTask> =
            self.tasks.list.iter().filter(|t| t.undone()).filter(runs_here).map(listed).collect();
        let mac = Listed {
            id: None,
            name: "this Mac".into(),
            here: true,
            os: workers::os_name(Os::Mac),
            arch: std::env::consts::ARCH.into(),
            state: if mine.is_empty() { "online" } else { "busy" },
            folders: self.remote_repos(),
            full_access: false,
            access: Default::default(),
            runners: crate::runner::RunnerId::ALL.iter().map(|r| r.name()).collect(),
            tasks: mine,
            cpu: here.cpu,
            cores: Some(here.cores.len()).filter(|n| *n > 0),
            memory: here.memory,
            ram: here.ram.map(ram),
            disk: disk(here.disk),
            lease_left: None,
        };
        // A job the worker has, or may (a `Start` unanswered): not one refused, ended or stopped.
        let running = |t: &&crate::tasks::Task| t.job.as_ref().is_some_and(|j| !j.stage.not_there() && j.resumes());
        let worker = |(at, w): (usize, &Worker)| {
            // Its load while up only: the last reading is stale once its link is lost.
            let up = w.vitals.as_ref().filter(|_| w.link == Link::Up);
            let started = self.worker_tasks(w.id).into_iter().filter(running);
            Listed {
                id: Some(at + 1),
                name: w.name.clone(),
                here: false,
                os: workers::os_name(w.os),
                arch: workers::arch_word(&w.arch),
                state: w.state(now).word(),
                folders: w.aliases.clone(),
                full_access: w.full(),
                access: w.runners.iter().map(|r| (r.name(), w.access(*r))).collect(),
                runners: w.runners.iter().map(|r| r.name()).collect(),
                tasks: started.map(listed).collect(),
                cpu: up.map(|v| v.cpu),
                cores: up.map(|v| v.cores.len()).filter(|n| *n > 0),
                memory: up.map(|v| v.memory),
                ram: up.and_then(|v| v.ram).map(ram),
                disk: disk(up.and_then(|v| v.disk)),
                lease_left: w.lease_left(now),
            }
        };
        std::iter::once(mac).chain(self.workers.iter().enumerate().map(worker)).collect()
    }

    /// `machines` for an agent on worker `there` (plan §14): the workers alone.
    pub fn machines_told(
        &self,
        there: WorkerId,
        now: u64,
        here: &crate::status_bar::Usage,
    ) -> Result<Vec<workers::ListedThere>, &'static str> {
        let listed = self.machines_listed(now, here)?.into_iter().filter(|machine| !machine.here);
        let told = |(w, machine): (&Worker, Listed)| workers::ListedThere {
            name: machine.name,
            yours: w.id == there,
            os: machine.os,
            arch: machine.arch,
            state: machine.state,
            folders: machine.folders,
            full_access: machine.full_access,
            access: machine.access,
            runners: machine.runners,
            cpu: machine.cpu,
            cores: machine.cores,
            memory: machine.memory,
            disk: machine.disk,
        };
        Ok(self.workers.iter().zip(listed).map(told).collect())
    }

    /// Whether an agent on a worker may file `line`, suggesting `machine`, or why not: decided and said by its own
    /// words and the workers alone, before a name is looked up here. Else a refusal would tell it which
    /// repositories, agents, skills and tabs this Mac has.
    pub fn line_there(&self, line: &str, machine: Option<&str>) -> Result<(), String> {
        // Of several lines, which is the title's depends on the names known here: `@name\nfix it >app`.
        if line.chars().any(char::is_control) {
            return Err("the line is one line: the rest goes in body".into());
        }
        let draft = crate::compose::parse_any(line);
        if draft.title.trim().is_empty() {
            return Err("the line needs a title besides its tags".into());
        }
        let Some(name) = machine else { return Ok(()) };
        let w = self.worker_named(name).ok_or_else(|| format!("no machine named {name}: see `machines`"))?;
        if w.link != Link::Up {
            return Err(format!("{} is {}", w.name, w.state(self.now).word()));
        }
        let shared = draft.repo.as_ref().map_or(w.full(), |repo| w.shares(repo));
        if !shared {
            return Err(format!("name one of {}'s folders with >repo: see `machines`", w.name));
        }
        // A saved agent's name is this Mac's: a runner's alone.
        let runs = |agent: &String| {
            RunnerId::named(crate::agents::split(agent).0).is_some_and(|runner| w.runners.contains(&runner))
        };
        match draft.agent.as_ref().is_none_or(runs) {
            true => Ok(()),
            false => Err(format!("with a machine, @agent is one of {}'s runners: see `machines`", w.name)),
        }
    }

    /// Whether task `by`'s agent, on a worker, may file one more, `coming` of its on their way: a worker cannot
    /// flood the inbox.
    pub fn files_there(&self, by: TaskId, coming: usize) -> Result<(), String> {
        let filed = self.tasks.list.iter().filter(|t| t.filed_by == Some(by) && t.undone());
        let waiting = filed.filter(|t| t.started_at.is_none()).count();
        match waiting + coming < workers::MAX_FILED_THERE {
            true => Ok(()),
            false => Err(format!("{} tasks you filed are not started yet: file no more", workers::MAX_FILED_THERE)),
        }
    }

    /// The worker that the provider's machine `host` is, once set up.
    pub fn host_worker(&self, host: &HostId) -> Option<&Worker> {
        self.workers.iter().find(|w| w.host.as_ref() == Some(host))
    }

    /// `workers` as the settings say it now.
    pub(super) fn set_reach(&mut self, reach: crate::settings::Workers) {
        self.hosts.retain(&self.workers_reach.providers, &reach.providers);
        self.workers_reach = reach;
    }

    /// The workers' machines, as the settings' providers reach them.
    fn set_up_hosts(&self) -> Vec<HostId> {
        let hosts = self.workers.iter().filter_map(|w| w.host.clone());
        hosts.filter(|h| self.workers_reach.providers.contains_key(&h.provider)).collect()
    }

    /// The machines as Machines shows them, each once: the workers', then those listed and not set up.
    /// A row's number is its place here.
    pub fn host_rows(&self) -> Vec<HostId> {
        let listed = self.hosts.all().filter(|h| self.host_worker(&h.id).is_none()).map(|h| h.id.clone());
        self.set_up_hosts().into_iter().chain(listed).collect()
    }

    /// Machine `id`: as listed, or, set up, as its worker says: nothing asks for a listing first. Its link
    /// up, it runs, whatever an older listing said.
    pub fn host_known(&self, id: &HostId) -> Option<crate::hosts::Host> {
        let listed = self.hosts.find(id).cloned();
        let provider = self.workers_reach.providers.contains_key(&id.provider);
        let Some(w) = self.host_worker(id).filter(|_| provider) else { return listed };
        let up = w.link == Link::Up;
        let unread = self.hosts.of.get(&id.provider).is_none_or(|l| l.list.is_none());
        match listed {
            Some(host) => Some(crate::hosts::Host { ready: host.ready || up, name: w.name.clone(), ..host }),
            None => (up || unread).then(|| crate::hosts::Host {
                id: id.clone(),
                name: w.name.clone(),
                os: w.os,
                ready: true,
                status: String::new(),
            }),
        }
    }

    /// What the user calls machine `id`; gone from the lists, its id.
    pub fn host_name(&self, id: &HostId) -> String {
        self.host_known(id).map_or_else(|| id.id.clone(), |h| h.name)
    }

    /// The machine `id`, if it can be set up now (`hosts::unfit`).
    fn host_fits(&self, id: &HostId) -> Option<crate::hosts::Host> {
        if self.hosts.deleting.as_ref().is_some_and(|going| going.id == id.id) {
            return None;
        }
        self.host_known(id).filter(|h| crate::hosts::unfit(h, self.host_worker(id), self.now).is_none())
    }

    /// Whether `ask` can be done now: one machine set up, and one deleted, at a time; one made at a
    /// time by a provider. None deleted as a task runs there, as far as is known.
    pub fn host_may(&self, ask: &HostAsk) -> bool {
        let provider = |key: &str| self.workers_reach.providers.get(key);
        match ask {
            HostAsk::Connect(id) => {
                let cloning =
                    [&self.hosts.cloning, &self.hosts.granting].into_iter().flatten().any(|at| at.id == id.id);
                self.hosts.connecting.is_none()
                    && !cloning
                    && self.host_varying(id).is_none()
                    && self.host_fits(id).is_some()
            }
            HostAsk::Create(key) => {
                let listed = self.hosts.of.get(key).is_some_and(|l| l.list.is_some());
                provider(key).is_some_and(|p| p.create.is_some()) && listed && !self.hosts.making.contains(key)
            }
            HostAsk::Delete(id) => {
                // By its id alone: two providers may list the same machine.
                let same = |at: &HostId| at.id == id.id;
                let busy = self.workers.iter().any(|w| w.host.as_ref().is_some_and(same) && self.worker_in_use(w));
                let connecting = self.hosts.connecting.as_ref().is_some_and(|(at, _)| same(at))
                    || self.hosts.cloning.as_ref().is_some_and(same)
                    || self.hosts.granting.as_ref().is_some_and(same)
                    || self.host_varying(id).is_some();
                provider(&id.provider).is_some_and(|p| p.delete.is_some())
                    // Listed: its id alone may be another machine's since the settings changed.
                    && self.hosts.find(id).is_some()
                    && !(busy || connecting || self.hosts.deleting.is_some())
            }
            HostAsk::Access(id, runner, access) => {
                let offered = self
                    .host_worker(id)
                    .is_some_and(|w| w.access(*runner) != *access && w.offers(*runner).contains(access));
                offered && self.host_levels(id, *runner)
            }
            HostAsk::Editor(id) => {
                provider(&id.provider).is_some_and(|p| p.editor.is_some())
                    && self.host_runs(id)
                    && self.hosts.opening.is_none()
            }
            HostAsk::Remove(id) => self.workers.iter().any(|w| w.id == *id),
            HostAsk::Tree(worker, alias, name) => self.tree_may_go(*worker, alias, name),
        }
    }

    /// Whether the user can change what `runner` may do on `id` now.
    pub(crate) fn host_levels(&self, id: &HostId, runner: RunnerId) -> bool {
        let worker = self.host_worker(id).filter(|w| w.link == Link::Up && workers::unrun(w, runner).is_none());
        // As a clone: it changes the same policy.
        worker.is_some() && self.host_clones(id)
    }

    /// Whether `ask` is done only at a yes in its row. An editor is not, nor access that takes nothing back.
    pub(crate) fn host_asks(&self, ask: &HostAsk) -> bool {
        match ask {
            HostAsk::Editor(_) => false,
            HostAsk::Access(id, runner, to) => {
                self.host_worker(id).is_none_or(|w| w.level_asks(*runner, *to).is_some())
            }
            _ => true,
        }
    }

    fn host_do(&mut self, ask: HostAsk, effects: &mut Vec<Effect>) {
        let by = |key: &str| self.workers_reach.providers.get(key).cloned().map(Box::new);
        match ask {
            HostAsk::Connect(id) => {
                let Some(host) = self.host_fits(&id) else { return };
                self.hosts.begin(&id);
                self.hosts.connecting = Some((id, Stage::Checking));
                effects.push(Effect::HostConnect { host });
            }
            HostAsk::Create(provider) => {
                let Some(by) = by(&provider) else { return };
                self.hosts.unmade.remove(&provider);
                self.hosts.making.insert(provider.clone());
                effects.push(Effect::HostCreate { provider, by });
            }
            HostAsk::Delete(host) => {
                let Some(by) = by(&host.provider) else { return };
                self.hosts.begin(&host);
                self.hosts.deleting = Some(host.clone());
                effects.push(Effect::HostDelete { host, by });
            }
            HostAsk::Access(host, runner, access) => {
                self.hosts.begin(&host);
                self.hosts.granting = Some(host.clone());
                effects.push(Effect::HostAccess { host, runner, access });
            }
            HostAsk::Editor(host) => {
                let Some(by) = by(&host.provider) else { return };
                // Nothing on it changes: what a clone there said stays.
                self.hosts.failed = self.hosts.failed.take().filter(|(of, _)| *of != host);
                self.hosts.opening = Some(host.clone());
                effects.push(Effect::HostEditor { host, by });
            }
            HostAsk::Remove(worker) => self.remove_worker(worker, effects),
            HostAsk::Tree(worker, alias, name) => self.drop_tree(worker, alias, name, effects),
        }
    }

    /// A question ends with its section, and once its yes would do nothing: never answered later.
    pub(super) fn settle_asked(&mut self) {
        let shows = self.sidebar() == Some(super::Section::Machines);
        if self.hosts.vars.as_ref().is_some_and(|v| !shows || !self.host_varies(&v.host)) {
            self.hosts.vars = None;
        }
        let Some(ask) = &self.hosts.asked else { return };
        // One that no longer asks has no words to show, nor a Cancel.
        if !shows || !self.host_may(ask) || !self.host_asks(ask) {
            self.hosts.asked = None;
        }
    }

    fn read_hosts(&mut self, provider: String, by: Box<crate::settings::Provider>, effects: &mut Vec<Effect>) {
        let listing = self.hosts.of.entry(provider.clone()).or_default();
        if listing.reading {
            listing.again = true;
            return;
        }
        listing.reading = true;
        effects.push(Effect::HostsRead { provider, by });
    }

    /// `provider`'s list read once a deletion ended: the machine gone, its worker
    /// goes; else its row says so.
    fn host_gone(&mut self, provider: &str, effects: &mut Vec<Effect>) {
        let Some(host) = self.hosts.deleting.clone().filter(|h| h.provider == provider) else { return };
        let Some(ended) = self.hosts.ended.take() else { return };
        self.hosts.deleting = None;
        let unread = self.hosts.of.get(provider).is_some_and(|l| l.why.is_some());
        let why = match ended {
            Err(why) => format!("Not deleted: {why}"),
            Ok(()) if unread => "Deleted, but the list could not be read: Refresh.".into(),
            Ok(()) if self.hosts.find(&host).is_some() => "Its delete ended, but it is still listed: Refresh.".into(),
            Ok(()) => {
                if let Some(worker) = self.host_worker(&host).map(|w| w.id) {
                    self.remove_worker(worker, effects);
                }
                return;
            }
        };
        self.hosts.failed = Some((host, why));
    }

    /// Whether `worker` runs a task, or may: one sent or waiting for its link, or its last word's
    /// jobs until its lease, its link lost, has ended them. One never sent has no lease: it goes out
    /// once the link is back.
    pub(crate) fn worker_in_use(&self, w: &Worker) -> bool {
        let over = matches!(w.link, Link::Lost { since }
            if w.offline_limit > 0 && self.now >= since.saturating_add(w.offline_limit));
        let job = |t: &crate::tasks::Task| t.job.as_ref().is_some_and(workers::Job::resumes);
        let unsent = |t: &crate::tasks::Task| job(t) && t.job.as_ref().is_some_and(|j| j.stage.not_there());
        // A call's members too: what they do there would be lost.
        let tasks: Vec<_> = self.tasks.all().filter(|t| t.machine == Some(w.id) && t.undone()).collect();
        let runs = || tasks.iter().any(|t| job(t) || self.agent_runs(&Subject::Task(t.id)));
        tasks.iter().any(|t| unsent(t)) || (!over && (w.vitals.as_ref().is_some_and(|v| v.jobs > 0) || runs()))
    }

    fn ask_signed(&mut self, host: HostId, effects: &mut Vec<Effect>) {
        let on = self.features.on(crate::features::Feature::Workers);
        if on && self.workers_reach.providers.contains_key(&host.provider) {
            self.hosts.sign_asks += 1;
            let ask = self.hosts.sign_asks;
            self.hosts.signed.entry(host.clone()).or_default().ask = ask;
            effects.push(Effect::HostSignCheck { host, ask });
        }
    }

    /// The sign-ins `host`'s row offers: each runner's, Claude's first; GitHub's once Claude is in.
    pub fn host_logins(&self, host: &HostId) -> Vec<Login> {
        let Some(signed) = self.hosts.signed.get(host).filter(|_| self.host_signs_in(host)) else { return Vec::new() };
        // One installed since its worker started is not run yet: Set up again… first.
        let runs = |r: &RunnerId| self.host_worker(host).is_some_and(|w| w.runners.is_empty() || w.runners.contains(r));
        let out = signed
            .runners
            .iter()
            .filter(|(runner, yes)| !**yes && runs(runner))
            .map(|(runner, _)| Login::Runner(*runner));
        let github = signed.runners.get(&RunnerId::DEFAULT) == Some(&true) && signed.github == Some(Gh::Out);
        out.chain(github.then_some(Login::GitHub)).collect()
    }

    /// Whether `host` is set up, running, and not being deleted.
    pub(crate) fn host_runs(&self, host: &HostId) -> bool {
        self.workers_reach.providers.contains_key(&host.provider)
            && self.host_known(host).is_some_and(|h| h.ready)
            && self.host_worker(host).is_some_and(|w| !self.leaving(w.id))
    }

    /// Whether it is being set up again. By its id alone: two providers may list the same machine.
    fn host_connects(&self, host: &HostId) -> bool {
        self.hosts.connecting.as_ref().is_some_and(|(at, _)| at.id == host.id)
    }

    /// Whether the user can sign in on `host` now: no other sign-in open.
    fn host_signs_in(&self, host: &HostId) -> bool {
        self.hosts.signing.is_none() && self.host_runs(host)
    }

    /// Whether `host`'s variables can be read and changed now. Its link is up: by its provider's settings as
    /// they are, this is the worker paired, no other machine a secret would go to.
    pub fn host_varies(&self, host: &HostId) -> bool {
        self.host_runs(host) && !self.host_connects(host) && self.host_worker(host).is_some_and(|w| w.link == Link::Up)
    }

    /// Whether `host`'s desktop opens: its provider says where it is.
    pub fn host_desktop(&self, host: &HostId) -> bool {
        let there = self.workers_reach.providers.get(&host.provider).is_some_and(|p| p.desktop.is_some());
        there && self.host_varies(host)
    }

    /// The change on its way to `host`'s variables.
    fn host_varying(&self, host: &HostId) -> Option<u64> {
        self.hosts.varying.iter().find(|(at, _)| at.id == host.id).map(|(_, ask)| *ask)
    }

    fn host_vars(&mut self, host: HostId, does: VarsDo, effects: &mut Vec<Effect>) {
        let open = self.hosts.vars.as_ref().filter(|v| v.host == host);
        let names = open.and_then(|v| v.names.clone());
        let varying = self.host_varying(&host);
        let idle = varying.is_none() && open.is_some_and(|v| !v.busy);
        let may = match &does {
            VarsDo::List => true,
            VarsDo::Paste | VarsDo::Import => idle,
            VarsDo::Remove(name) => idle && names.iter().flatten().any(|n| n == name),
        };
        if !may || !self.host_varies(&host) {
            return;
        }
        let (ask, picks) = (varying.unwrap_or(self.hosts.var_asks + 1), does == VarsDo::Import);
        let vars = crate::hosts::Vars { host: host.clone(), ask, names, busy: true, picks, why: None };
        self.hosts.vars = Some(vars);
        // Opened again while one goes: its answer has the names.
        if varying.is_some() {
            return;
        }
        self.hosts.var_asks = ask;
        if does != VarsDo::List {
            self.hosts.varying.insert(host.clone(), ask);
        }
        effects.push(Effect::HostVars { host, ask, does });
    }

    fn host_vars_said(&mut self, ask: u64, result: Option<Result<Vec<String>, String>>) {
        let changed = self.hosts.varying.iter().find(|(_, at)| **at == ask).map(|(host, _)| host.clone());
        if let Some(host) = &changed {
            self.hosts.varying.remove(host);
        }
        match (self.hosts.vars.as_mut().filter(|v| v.ask == ask), result) {
            (Some(v), result) => {
                (v.busy, v.picks) = (false, false);
                match result {
                    Some(Ok(names)) => v.names = Some(names),
                    Some(Err(why)) => v.why = Some(why),
                    None => {}
                }
            }
            // Closed meanwhile: its row says it.
            (None, Some(Err(why))) => {
                self.hosts.failed =
                    changed.map(|host| (host, format!("Its variables: {why}"))).or(self.hosts.failed.take());
            }
            (None, _) => {}
        }
    }

    /// Whether a repository can be cloned on `host` now: not being set up again, no other clone on a machine.
    pub fn host_clones(&self, host: &HostId) -> bool {
        self.hosts.cloning.is_none()
            && self.hosts.granting.is_none()
            && !self.host_connects(host)
            && self.host_runs(host)
    }

    /// Whether Add repo… opens for `host`: it can clone now, or does.
    pub fn host_adds(&self, host: &HostId) -> bool {
        self.hosts.cloning.as_ref() == Some(host) || self.host_clones(host)
    }

    /// The clone dialog's rows. For a machine: the one the line names, then this Mac's repositories and
    /// what was asked for there, by what is typed, in one order however each stands.
    pub fn clone_rows(&self) -> Vec<(crate::clone::Remote, Standing)> {
        let Some(dialog) = &self.clone else { return Vec::new() };
        let named = dialog.rows();
        let Some(host) = &dialog.on else { return named.into_iter().map(|r| (r, Standing::New)).collect() };
        let clones: &[_] = if self.hosts.cloning.as_ref() == Some(host) { &self.hosts.clones } else { &[] };
        let worker = self.host_worker(host);
        let landed = self.hosts.cloned.as_ref().filter(|(at, _)| at == host).map(|(_, names)| names);
        let typed = dialog.query.text().trim().to_lowercase();
        // The named first: ↵ on a whole `octo/app` is never `octo/app-web`.
        let mut rows = dialog.offers.clone();
        rows.extend(clones.iter().filter(|c| !dialog.offers.iter().any(|r| r.is(c))).cloned());
        rows.retain(|r| r.slug().to_lowercase().contains(&typed) && !named.iter().any(|n| n.is(r)));
        rows.sort_by_cached_key(|r| r.slug().to_lowercase());
        let standing = |r: &crate::clone::Remote| match clones.iter().position(|c| c.is(r)) {
            Some(0) => Standing::Cloning,
            Some(_) => Standing::Waiting,
            // Just cloned: there before its worker's list says so.
            None if worker.is_some_and(|w| w.shares(&r.name)) || landed.is_some_and(|l| l.contains(&r.name)) => {
                Standing::There
            }
            None => Standing::New,
        };
        named.into_iter().chain(rows).map(|r| (standing(&r), r)).map(|(standing, r)| (r, standing)).collect()
    }

    /// The repository the clone dialog's keys are on.
    fn clone_at(&self) -> Option<crate::clone::Remote> {
        let at = self.clone.as_ref()?.selected;
        self.clone_rows().into_iter().nth(at).map(|(r, _)| r)
    }

    /// The rows changed: the keys stay on `at`, else on the row now there, or the last.
    fn clone_keep(&mut self, at: Option<crate::clone::Remote>) {
        let rows = self.clone_rows();
        let Some(dialog) = &mut self.clone else { return };
        let found = at.and_then(|at| rows.iter().position(|(r, _)| r.is(&at)));
        dialog.selected = found.unwrap_or(dialog.selected.min(rows.len().saturating_sub(1)));
    }

    /// ↵ in the clone dialog for `host`: cloned there, or after those on their way, and the dialog closes: the
    /// machine's row shows it. One waiting is taken off, the dialog open. One marked there warns first: a folder of its
    /// name may be another owner's, or gone. Chosen again it is asked for: the worker never clones over one.
    pub(super) fn host_clone(
        &mut self,
        host: HostId,
        remote: crate::clone::Remote,
        standing: Standing,
        effects: &mut Vec<Effect>,
    ) {
        match standing {
            Standing::Cloning => {}
            Standing::There if self.clone.as_ref().is_some_and(|d| d.warned.as_ref() != Some(&remote)) => {
                if let Some(dialog) = &mut self.clone {
                    let (name, slug) = (&remote.name, remote.slug());
                    let said = format!("A folder named {name} is there already. ↵ again asks for {slug} all the same");
                    (dialog.said, dialog.warned) = (Some(said), Some(remote));
                }
                return;
            }
            Standing::Waiting => {
                let at = self.clone_at();
                self.hosts.clones.retain(|r| !r.is(&remote));
                return self.clone_keep(at);
            }
            _ if self.hosts.cloning.as_ref() == Some(&host) => self.hosts.clones.push(remote),
            _ if self.host_clones(&host) => {
                self.hosts.begin(&host);
                (self.hosts.unclonable, self.hosts.cloned) = (None, None);
                (self.hosts.cloning, self.hosts.clones) = (Some(host.clone()), vec![remote.clone()]);
                effects.push(Effect::HostClone { host, remote });
            }
            _ => {
                if let Some(dialog) = &mut self.clone {
                    dialog.said = Some("That machine cannot clone now: see its row in Machines".into());
                }
                return;
            }
        }
        self.clone = None;
        // Unpinned, Machines closed as the list opened: back, as the clone shows there.
        if self.sidebar() != Some(super::Section::Machines) {
            self.open_section(super::Section::Machines, effects);
        }
    }

    /// A terminal at the sign-in on `host`: one at a time.
    fn sign_in(&mut self, host: HostId, login: Login, effects: &mut Vec<Effect>) {
        if self.host_logins(&host).contains(&login) {
            let pane = self.home_tab(&login.title(), crate::Kind::Terminal, effects);
            self.hosts.signing =
                Some(crate::hosts::Signing { pane, host: host.clone(), login, code: None, failed: false });
            effects.push(Effect::HostSignIn { pane, host, login });
        }
    }

    /// The machine `pane`'s terminal is on, opened by Open terminal.
    pub(crate) fn shell_host(&self, pane: crate::PaneId) -> Option<&HostId> {
        self.hosts.shells.iter().find(|(p, _)| *p == pane).map(|(_, host)| host)
    }

    /// What names `pane`'s terminal on a machine: the machine, never a folder of this Mac's.
    pub fn shell_title(&self, pane: crate::PaneId) -> Option<String> {
        let host = self.shell_host(pane)?;
        Some(self.host_worker(host).map_or_else(|| self.host_name(host), |w| w.name.clone()))
    }

    /// Open terminal: beside the focused pane, as Open desktop. SSH reaches it, its worker's link up or not.
    fn host_shell(&mut self, host: HostId, effects: &mut Vec<Effect>) {
        if !self.host_runs(&host) {
            return;
        }
        // A pane takes the keyboard: the list and the rail give it up.
        (self.list, self.rail_focus) = (None, None);
        let pane = self.open(crate::Kind::Terminal, crate::layout::Axis::Right, None, effects);
        self.hosts.shells.push((pane, host.clone()));
        effects.push(Effect::HostShell { pane, host });
    }

    /// Whether `action` closes or moves the open sign-in's terminal.
    pub(super) fn takes_sign_in(&self, action: &Action) -> bool {
        let Some(at) = self.hosts.signing.as_ref().map(|s| s.pane) else { return false };
        match action {
            Action::Close { pane } | Action::MovePane { pane, .. } => pane.or(self.focused) == Some(at),
            Action::DropPane { source, .. } => *source == at,
            Action::CloseTab { index } => {
                self.tab_panes().get(index.unwrap_or(self.active)).is_some_and(|panes| panes.contains(&at))
            }
            _ => false,
        }
    }

    /// Its terminal closed, by the sign-in's end or the user: the machine is asked how it went.
    pub(super) fn settle_sign_in(&mut self, effects: &mut Vec<Effect>) {
        let panes = &self.panes;
        let closed: Vec<_> = self.hosts.shells.extract_if(.., |(at, _)| !panes.iter().any(|p| p.id == *at)).collect();
        // The user may have signed in there by hand.
        closed.into_iter().for_each(|(_, host)| self.ask_signed(host, effects));
        if let Some(s) = self.hosts.signing.take_if(|s| !self.panes.iter().any(|p| p.id == s.pane)) {
            self.ask_signed(s.host, effects);
        }
    }

    /// Whether `worker`'s machine is being deleted: by its id alone, as `host_may`.
    pub(crate) fn leaving(&self, worker: WorkerId) -> bool {
        let Some(going) = &self.hosts.deleting else { return false };
        self.workers.iter().any(|w| w.id == worker && w.host.as_ref().is_some_and(|h| h.id == going.id))
    }

    /// Whether New task… is offered on `worker`: not while it is being deleted.
    pub fn takes_new_task(&self, worker: WorkerId) -> bool {
        self.workers.iter().any(|w| w.id == worker) && !self.leaving(worker)
    }

    /// A machine's New task…: the box, that machine picked (`box_picking`).
    fn machine_new_task(&mut self, worker: WorkerId, effects: &mut Vec<Effect>) {
        let name = self.workers.iter().find(|w| w.id == worker).map(|w| w.name.clone());
        let Some(name) = name.filter(|_| self.takes_new_task(worker)) else { return };
        self.box_picking('%', name, effects);
    }

    /// The task's box (`task_box`), `name` picked in its `mark` picker, whichever its line had. Whether it was.
    pub(crate) fn box_picking(&mut self, mark: char, name: String, effects: &mut Vec<Effect>) -> bool {
        self.task_box(effects) && self.pick_over(mark, Some(name))
    }

    /// A task's box as ⌘N opens it, or the open one brought here. False: something is in its way.
    pub(crate) fn task_box(&mut self, effects: &mut Vec<Effect>) -> bool {
        if self.capture.is_some() {
            return false;
        }
        if self.compose.is_none() {
            let open = Action::OpenCompose { text: String::new() };
            if self.waits(&open).is_some() {
                return false;
            }
            self.act(open, effects);
        } else if self.compose_elsewhere() {
            self.compose_here();
        }
        // A routine's, an agent's, an app's or a quick note's draft is no task's: kept, for a box of its own.
        if !self.box_tasks() || self.quick.is_some() {
            self.put_compose_aside();
            self.open_box(String::new(), false, effects);
        }
        true
    }

    /// The paired machine the Machine view's group `name` stands for, if it takes a new task.
    fn group_worker(&self, name: &str) -> Option<WorkerId> {
        self.workers.iter().find(|w| w.name.eq_ignore_ascii_case(name) && !self.leaving(w.id)).map(|w| w.id)
    }

    /// Whether a group's name in Tasks has a +: not a removed machine's, nor one being deleted.
    pub fn group_takes_task(&self, view: TasksView, group: Option<&str>) -> bool {
        view != TasksView::Machine || group.is_none_or(|name| self.group_worker(name).is_some())
    }

    /// The + on a group's name in Tasks: the box with what puts its task in that group, whatever its line
    /// had. A repository's name picks it, another the `#project` (and the repository its note links).
    pub(super) fn group_new_task(&mut self, view: TasksView, group: Option<String>, effects: &mut Vec<Effect>) {
        if view == TasksView::Machine {
            match group {
                Some(name) => self.group_worker(&name).into_iter().for_each(|id| self.machine_new_task(id, effects)),
                None => _ = self.task_box(effects) && self.pick_over('%', None),
            }
            return;
        }
        if view != TasksView::Project || !self.task_box(effects) {
            return;
        }
        self.over_last_group(|m| m.group_project(group, effects));
    }

    /// The open box's task in the project `name`, never a repository of that name.
    pub(crate) fn tag_new_task(&mut self, name: &str) {
        let repo = self.project_named(name).and_then(|of| self.project_repo(&of.path));
        self.over_last_group(|m| {
            // One made a moment ago is not read yet: its picker has no such row. A client's line keeps its own.
            let new = |m: &mut Self| {
                m.pick_over('#', None);
                m.compose_picked.project = Some(name.into());
                true
            };
            m.pick_project(name, repo) || m.names_notes() && new(m)
        });
    }

    /// `pick`, a group's or a project's + in the open box: what the last one's brought goes, with what was read
    /// there; the user's own choice stays.
    /// `pick` false: nothing it could pick, all stays.
    fn over_last_group(&mut self, pick: impl FnOnce(&mut Self) -> bool) {
        let users = self.place_chosen();
        let read_for = |m: &Model| (m.compose_repo(), m.compose_line().cloned());
        let (read, paths, line) = (read_for(self), self.known.paths.clone(), self.known_line.clone());
        let (was, worktree) = (self.compose_picked.clone(), self.compose_worktree);
        // A folder taken in it is the user's choice: it keeps its repository, while it is there.
        let holds = |m: &Model| {
            let repo = m.compose_picked.repo.as_deref().and_then(|repo| m.repo_named(repo));
            let of = |repo: String, taken: &super::Taken| {
                taken.repo.as_ref() == Some(&repo) || crate::paths::inside(&repo, &taken.place)
            };
            repo.zip(m.compose_taken()).is_some_and(|(repo, taken)| of(repo, taken))
        };
        let held = was.grouped && holds(self);
        if was.grouped && !held {
            // "This checkout" was of it too, unless the line names another; "this workspace" never is.
            self.compose_worktree |= users.0.is_none() && self.where_tab().is_some();
            let picked = &mut self.compose_picked;
            (picked.repo, picked.branch, picked.no_repo, picked.grouped) = (None, None, false, false);
            (self.known.paths, self.known_line) = (Vec::new(), None);
        }
        if !pick(self) {
            (self.compose_picked, self.compose_worktree) = (was, worktree);
            (self.known.paths, self.known_line) = (paths, line);
            return;
        }
        let still = held && holds(self);
        self.compose_picked.grouped = still || self.place_chosen() != users;
        // The same line in the same checkout: the shell does not read it again.
        if read_for(self) == read {
            (self.known.paths, self.known_line) = (paths, line);
        }
    }

    /// Where the user said the box's task goes: the repository typed, else picked (its path: the same however it is
    /// spelled), or "no repository". Not what a group's + brought, nor a machine's one folder.
    fn place_chosen(&self) -> (Option<String>, bool) {
        let typed = self.compose_line().and_then(|line| self.draft(line).repo);
        let picked = Some(&self.compose_picked).filter(|picked| typed.is_none() && !picked.grouped);
        let none = picked.is_some_and(|picked| picked.no_repo);
        let repo = typed.or_else(|| picked?.repo.clone());
        (repo.map(|repo| self.repo_named(&repo).unwrap_or(repo)), none)
    }

    /// The open box's task in the Project view's `group`.
    fn group_project(&mut self, group: Option<String>, effects: &mut Vec<Effect>) -> bool {
        let Some(name) = group else {
            self.pick_over('#', None);
            self.pick_over('>', None);
            // A machine's one folder may be a repository's group here: this Mac, then.
            let there = self.compose_draft().filter(|draft| draft.machine.is_some()).and_then(|draft| draft.repo);
            if there.is_some_and(|repo| self.repo_named(&repo).is_some()) {
                self.pick_over('%', None);
            }
            return true;
        };
        let repo = self.repos.iter().find(|repo| repo.name.eq_ignore_ascii_case(&name)).map(|repo| repo.path.clone());
        if let Some(path) = repo {
            self.pick_over('#', None);
            self.repo_new_task(path, None, effects);
            return true;
        }
        let repo = self.project_named(&name).and_then(|of| self.project_repo(&of.path));
        self.pick_project(&name, repo)
    }

    /// A project's + in Projects: as its group's in Tasks, `repo` the one its note links.
    pub(crate) fn project_over(&mut self, name: &str, repo: Option<String>) {
        self.over_last_group(|m| m.pick_project(name, repo));
    }

    /// The project `name` for the box's task, whichever its line had, and `repo` unless the line says where.
    /// False: its picker does not offer it (a client wrote the line).
    fn pick_project(&mut self, name: &str, repo: Option<String>) -> bool {
        // As its picker spells it: a task's `Atlas` stands for the folder `atlas`.
        // `équipe` and `Équipe` are two groups in Tasks: its own spelling first.
        let rows = self.picker_rows('#').into_iter().filter(|row| row.kind != super::pickers::NONE);
        let names: Vec<String> = rows.map(|row| row.name).collect();
        let own = names.iter().find(|n| n.eq_ignore_ascii_case(name));
        let listed = own.or_else(|| names.iter().find(|n| n.to_lowercase() == name.to_lowercase())).cloned();
        if listed.is_none() || !self.pick_over('#', listed) {
            return false;
        }
        if let Some(repo) = repo.filter(|_| !self.compose_place_said()) {
            self.pick_over('>', Some(repo));
        }
        true
    }

    /// `compose_pick`, but only the line's read tags go: one that just looks it (`>results`, no repository) stays.
    /// False: refused, the line as it was.
    pub(super) fn pick_over(&mut self, mark: char, name: Option<String>) -> bool {
        if self.pick_refused(mark, name.as_ref()) {
            return false;
        }
        let mut text = self.compose_line().cloned().unwrap_or_default();
        for span in self.compose_spans().into_iter().rev().filter(|span| span.mark == mark) {
            let space = text[span.range.end..].starts_with(' ');
            text.replace_range(span.range.start..span.range.end + usize::from(space), "");
        }
        let was = self.compose.clone();
        self.compose_pick(mark, name);
        self.compose = was;
        if let Some(field) = self.compose.as_mut().filter(|field| *field.text() != text) {
            field.splice(0..field.text().len(), &text);
        }
        true
    }

    /// `worker`'s tasks not done, as the Tasks section draws and orders them: what its row shows open.
    pub fn tasks_there(&self, worker: WorkerId, now: u64) -> Vec<TaskRow> {
        let lines = self.room_lines();
        self.places_there(worker)
            .map(|at| {
                // No machine: under its own already.
                let mut row = TaskRow { machine: None, ..self.place_row(&at, &lines, now) };
                // Still on this Mac: its agent saves a handoff, or its work is on its way.
                if at.task.machine.is_none() {
                    (row.fact, row.worktree) = (Some("moving here".into()), None);
                }
                row
            })
            .collect()
    }

    fn places_there(&self, worker: WorkerId) -> impl Iterator<Item = super::TaskPlace<'_>> {
        self.task_places()
            .into_iter()
            .filter(move |place| self.on_or_moving(place.task) == Some(worker) && place.task.undone())
    }

    /// The machine whose row lists `task`: the one it is on, else the one it moves to, from the user's Move
    /// until it is there or the move fails.
    fn on_or_moving(&self, task: &crate::tasks::Task) -> Option<WorkerId> {
        let sending = || self.sending.iter().find(|m| m.task == task.id).map(|m| m.worker);
        // Only picked, nothing sent: not moving yet.
        let asked = || self.handing(task.id).filter(|handing| handing.armed).and_then(|h| self.mover(&h.to.key));
        task.machine.or_else(sending).or_else(asked)
    }

    /// What a closed row says of its tasks: `1 needs you · 2 running · 1 moving here`. None: it has none.
    pub fn machine_counts(&self, worker: WorkerId) -> Option<String> {
        let (places, moving): (Vec<_>, Vec<_>) = self.places_there(worker).partition(|at| at.task.machine.is_some());
        let runs = places.chunk_by(|a, b| a.heading == b.heading);
        let said = runs.map(|run| format!("{} {}", run.len(), run[0].heading.title().to_lowercase()));
        let moving = (!moving.is_empty()).then(|| format!("{} moving here", moving.len()));
        let said: Vec<_> = said.chain(moving).collect();
        (!said.is_empty()).then(|| said.join(" · "))
    }

    /// Whether task `id`'s row is on show: in the open section's list, or under its machine's open row.
    pub(crate) fn task_listed(&self, id: TaskId) -> bool {
        if self.sidebar() != Some(super::Section::Machines) {
            return self.list_rows().contains(&crate::list::ListRow::Task(id));
        }
        let of = self.tasks.get(id).filter(|task| task.undone()).and_then(|task| self.on_or_moving(task));
        of.is_some_and(|of| self.machines_open.contains(&of))
    }

    /// The tasks on `worker` not done, oldest first.
    pub fn worker_tasks(&self, worker: WorkerId) -> Vec<&crate::tasks::Task> {
        self.tasks.list.iter().filter(|t| t.machine == Some(worker) && t.undone()).collect()
    }

    fn remove_worker(&mut self, worker: WorkerId, effects: &mut Vec<Effect>) {
        if let Some(w) = self.workers.iter().find(|w| w.id == worker) {
            effects.push(Effect::WorkerForget(worker));
            // What landed there is said on its row alone.
            self.hosts.cloned = self.hosts.cloned.take().filter(|(at, _)| w.host.as_ref() != Some(at));
            // Removed while it is set up again: what comes of that adds it back no more.
            if w.host.is_some() && w.host.as_ref() == self.hosts.connecting.as_ref().map(|(id, _)| id) {
                self.hosts.connecting = None;
            }
        }
        self.workers.retain(|w| w.id != worker);
        self.prune_open();
        let unstarted: Vec<TaskId> = (self.tasks.all())
            .filter(|t| t.machine == Some(worker))
            .map(|t| t.id)
            .filter(|id| !self.task_started(*id))
            .collect();
        for id in unstarted {
            self.tasks.set_machine(id, None);
        }
    }

    /// Its name must read as a `%` tag, and name it alone.
    fn add_worker(&mut self, worker: Worker) {
        self.workers_read = true;
        let taken = self.workers.iter().any(|w| w.id == worker.id || w.name.eq_ignore_ascii_case(&worker.name));
        let tag = crate::compose::taggable('%', &worker.name) && worker.name.chars().count() <= MAX_TAG;
        if !taken && tag {
            self.workers.push(worker);
        }
    }

    /// A pairing whose handshake may be under way is told to end: its code burned.
    pub(super) fn end_pairing(&mut self, effects: &mut Vec<Effect>) {
        if matches!(self.pairing, Some(Pairing::Waiting { .. } | Pairing::Compare { .. } | Pairing::Confirmed { .. })) {
            effects.push(Effect::WorkerPairCancel);
        }
    }

    /// The shell's word on the pairing: each step only after the one before it.
    fn pair_step(&mut self, step: PairStep) {
        self.pairing = match (self.pairing.take(), step) {
            (Some(Pairing::Code { .. }), PairStep::Waiting { closes }) => Some(Pairing::Waiting { closes }),
            (Some(Pairing::Code { .. }), PairStep::Mistyped { why }) => Some(Pairing::Code { error: Some(why) }),
            (Some(Pairing::Waiting { closes }), PairStep::Compare { peer }) => {
                Some(Pairing::Compare { peer, allowed: false, closes })
            }
            (Some(Pairing::Compare { peer, closes, .. }), PairStep::Allowed) => {
                Some(Pairing::Compare { peer, allowed: true, closes })
            }
            // Paired again (its user forgot this Mac): the new pairing's row replaces its old one.
            (Some(Pairing::Confirmed { .. }), PairStep::Paired { worker }) => {
                self.workers.retain(|w| w.id != worker.id);
                self.add_worker(worker);
                self.prune_open();
                None
            }
            (Some(_), PairStep::Failed { why }) => Some(Pairing::Failed { why }),
            (pairing, _) => pairing,
        };
    }

    /// A task on a worker (`workers` flag): it runs there, drawn here from its events.
    pub fn on_worker(&self, subject: &Subject) -> bool {
        let on = self.features.on(crate::features::Feature::Workers);
        on && subject.task().and_then(|id| self.tasks.get(id)).is_some_and(|t| t.machine.is_some())
    }

    /// The worker a task runs on, by its task's conversation (`workers` flag).
    pub fn worker_of(&self, subject: &Subject) -> Option<&Worker> {
        let id = self.tasks.get(subject.task().filter(|_| self.on_worker(subject))?)?.machine?;
        self.workers.iter().find(|w| w.id == id)
    }

    /// That worker while its link is down: what its agent does is not known here.
    pub fn away_worker(&self, subject: &Subject) -> Option<&Worker> {
        self.worker_of(subject).filter(|w| w.link != Link::Up)
    }

    /// What its working line says then, and since when (`Worker::away`).
    pub fn away_words(&self, subject: &Subject, now: u64) -> Option<(String, u64)> {
        let job = self.tasks.get(subject.task()?)?.job.as_ref();
        self.away_worker(subject)?.away(now, !job.is_some_and(|job| job.stage.not_there()))
    }

    /// Whether a task's agent ever started, or is starting (its worktree being made): it is never
    /// re-routed.
    pub(crate) fn task_started(&self, id: TaskId) -> bool {
        let ran = |t: &crate::tasks::Task| t.started_at.is_some() || t.session.is_some() || !t.work.is_empty();
        let making = self.making.iter().any(|m| m.task == id);
        making || self.agent_runs(&Subject::Task(id)) || self.tasks.get(id).is_some_and(ran)
    }

    /// Nor was it sent to a worker: what its start uses can change, and Cancel takes it off the list.
    pub(crate) fn never_started(&self, id: TaskId) -> bool {
        !self.dispatches.iter().any(|d| d.task == id) && !self.task_started(id)
    }

    /// The alias a paired worker grants named `name` (flag on): a `>` tag for a repository this
    /// Mac does not have.
    pub(crate) fn worker_alias(&self, name: &str) -> bool {
        let on = self.features.on(crate::features::Feature::Workers);
        on && self.workers.iter().any(|w| w.shares(name))
    }

    /// A task moves from or to `worker`: it takes one at a time, either way.
    pub fn worker_moves(&self, worker: WorkerId) -> bool {
        self.returning.iter().any(|r| r.worker == worker) || self.sending.iter().any(|m| m.worker == worker)
    }

    /// The machine `task` is on, by name, one removed since too; none: this Mac, or the flag is off.
    pub(crate) fn machine_of(&self, task: &crate::tasks::Task) -> Option<&str> {
        let on = self.features.on(crate::features::Feature::Workers);
        let id = task.machine.filter(|_| on)?;
        Some(self.workers.iter().find(|w| w.id == id).map_or("a removed machine", |w| w.name.as_str()))
    }

    /// The paired worker a `%name` tag names, whatever the case; none with the flag off.
    pub(crate) fn worker_named(&self, name: &str) -> Option<&Worker> {
        let on = self.features.on(crate::features::Feature::Workers);
        self.workers.iter().filter(|_| on).find(|w| w.name.eq_ignore_ascii_case(name))
    }

    /// Where `draft` would run and why: its chip (`workers::suggest`). This Mac with the flag off.
    pub fn machine_for(&self, draft: &Draft) -> Choice {
        let on = self.features.on(crate::features::Feature::Workers);
        let staying = self.workers.iter().filter(|w| on && !self.leaving(w.id));
        let workers: Vec<Worker> = staying.cloned().collect();
        let path = draft.repo.as_deref().and_then(|name| self.repo_named(name));
        // A worktree's `>name` asks for its repository: a worker grants a repository by its name.
        let tagged = self.box_machine(draft);
        let there = |name| tagged.map_or_else(|| self.repo_of(name).unwrap_or(name), |w| self.alias_there(w, name));
        let alias = draft.repo.as_deref().map(there);
        // The newest task of the repository (a worker's: of its alias) says where it last ran: this Mac too.
        let of_repo = |t: &&crate::tasks::Task| match (&path, alias) {
            (Some(path), _) => t.repo.as_deref() == Some(path.as_str()),
            (None, Some(alias)) => t.alias.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(alias)),
            (None, None) => false,
        };
        let newest = self.tasks.list.iter().rev().find(of_repo);
        let last = newest.and_then(|t| t.machine);
        let ask = Ask {
            runner: self.agent_runner(draft.agent.as_deref()),
            alias,
            here: path.is_some(),
            tag: draft.machine.as_deref(),
            os: None,
            last,
            words: &draft.title,
        };
        workers::suggest(&workers, &ask)
    }

    /// Whether a machine is paired (flag on): the new-task box offers one, a task's card says where it runs.
    pub fn machines_offered(&self) -> bool {
        self.features.on(crate::features::Feature::Workers) && !self.workers.is_empty()
    }

    /// Each paired worker as the box lists it: its name, its state and how many folders it shares.
    pub(super) fn machine_rows(&self) -> impl Iterator<Item = (&str, String)> {
        self.workers.iter().filter(|_| self.machines_offered()).map(|w| {
            let folders = match w.folders {
                // Not heard from since the app started: not known.
                0 if w.link != Link::Up => String::new(),
                1 => " · 1 folder".to_string(),
                n => format!(" · {n} folders"),
            };
            let full = if w.full() { " · full access" } else { "" };
            (w.name.as_str(), format!("{}{folders}{full}", w.state(self.now).word()))
        })
    }

    /// The worker `draft` names.
    pub(super) fn box_machine(&self, draft: &Draft) -> Option<&Worker> {
        draft.machine.as_deref().and_then(|name| self.worker_named(name))
    }

    /// Whether `agent`'s task runs in `worker`'s home folder, no repository named: its runner has all of the machine.
    pub(super) fn gives_home(&self, worker: &Worker, agent: Option<&str>) -> bool {
        worker.access(self.agent_runner(agent).unwrap_or(crate::runner::RunnerId::DEFAULT)) == workers::Access::Full
    }

    /// The folder a task on `worker` runs in with none named: the repository the box would use here, if shared
    /// there too, else the only one shared. A folder of this Mac the user took is not there: none. All of the machine `agent`'s: its home.
    pub(super) fn machine_folder(&self, worker: &Worker, agent: Option<&str>) -> Option<String> {
        // Not `compose_folder`: that asks for this very folder.
        if self.taken_named().is_some() || self.gives_home(worker, agent) {
            return None;
        }
        let at = self.box_shared_place().0;
        let of = |r: &&crate::repos::Repo| super::worktrees::paths(r).any(|path| Some(path) == at.as_deref());
        let here = self.repos.iter().find(of).map(|r| r.name.as_str());
        let same = here.and_then(|name| worker.aliases.iter().find(|a| a.eq_ignore_ascii_case(name)));
        let only = worker.aliases.first().filter(|_| worker.folders == 1);
        same.or(only).cloned()
    }

    /// Whether the open box's line may name a machine: not a routine's or an agent's.
    pub(super) fn box_machines(&self) -> bool {
        self.machines_offered() && self.box_tasks()
    }

    /// Whether the box's line names a machine: one still paired, or picked and removed since.
    pub(super) fn box_sends(&self) -> bool {
        self.box_read().box_sends()
    }

    /// `name` (a `>` tag's) as `worker` grants it: its own alias first, else a worktree's repository.
    pub(super) fn alias_there<'a>(&'a self, worker: &Worker, name: &'a str) -> &'a str {
        if worker.shares(name) { name } else { self.repo_of(name).unwrap_or(name) }
    }

    /// Why the box's line cannot run on the machine it names, and what to do: said at ↵, as it never runs
    /// here instead. `None`: it can, or it names none.
    pub(super) fn box_refused(&self) -> Option<String> {
        let draft = self.compose_draft()?;
        let Some(name) = draft.machine.as_ref() else {
            // A checkout picked and removed since: said, never the workspace's instead.
            // A folder taken wins over it (`compose_plan`).
            let picked = draft.repo.as_ref().filter(|_| self.compose_folder().is_none());
            let gone = picked.filter(|at| at.starts_with('/') && !self.repo_listed(at));
            if gone.is_some() {
                return Some("the checkout you picked is gone: pick another".into());
            }
            // Its branch checked out since, e.g. by another task: git would refuse a second.
            let made = self.box_worktree().filter(|made| made.there && self.checked_out(&made.repo, &made.branch));
            return made.map(|made| format!("{} has a checkout now: pick it again", made.branch));
        };
        // A client's words, or its ↵: only the user's own line goes to another machine.
        if !self.by_user || self.compose_theirs {
            return Some(format!("only a line you wrote runs on {name}: write it again, or pick this Mac"));
        }
        if self.compose_picked.theirs {
            return Some(format!("an agent changed its folder, agent or effort: pick {name} again to clear them"));
        }
        let Some(worker) = self.box_machine(&draft) else {
            return Some(format!("{name} is no longer paired: pick another machine"));
        };
        let name = &worker.name;
        if self.leaving(worker.id) {
            return Some(format!("{name} is being deleted: pick another machine"));
        }
        if worker.link != Link::Up && worker.runners.is_empty() {
            return Some(format!("{name} has not connected yet: try again once it is online"));
        }
        // A level picked that it cannot give: never started at another, looser maybe.
        if let Some(access) = self.compose_picked.access
            && !self.agent_runner(draft.agent.as_deref()).is_some_and(|r| worker.task_levels(r).contains(&access))
        {
            let why = match worker.raises {
                None => "Set up again… in Machines, or pick its default",
                Some(_) => "pick its default",
            };
            return Some(format!("{name} cannot give a task {} of its own: {why}", access.label()));
        }
        let alias = draft.repo.as_deref().map(|repo| self.alias_there(worker, repo));
        // The home folder is Full access's alone.
        if let Some(access) =
            self.compose_picked.access.filter(|a| alias.is_none() && *a != workers::Access::Full && worker.full())
        {
            return Some(format!("{name} runs {} in a shared folder alone: name one", access.label()));
        }
        let ask = Ask { runner: self.agent_runner(draft.agent.as_deref()), alias, ..Ask::default() };
        // One it names, not found, or this Mac's: never the home folder in its place.
        let named = not_found(&draft.title).or_else(|| self.taken_named().map(|taken| taken.typed.clone()));
        let named = named.filter(|_| alias.is_none());
        if let Some(named) = named.as_ref().filter(|_| self.gives_home(worker, draft.agent.as_deref())) {
            return Some(format!("{name} has no {named}: name a folder shared there, or none for its home"));
        }
        let Some(why) = workers::unfit(worker, &ask) else { return self.signed_out(worker, ask.runner) };
        // Its folder is there: what is missing is the agent.
        if alias.is_some_and(|alias| worker.shares(alias)) {
            return Some(format!("{name} {why}: pick another agent or machine"));
        }
        if worker.folders == 0 {
            return Some(format!("{name} shares no folder yet: clone or share one in Machines"));
        }
        if worker.aliases.is_empty() {
            return Some(format!("{name} shares no folder a > tag can name: rename one there"));
        }
        let some: Vec<String> = worker.aliases.iter().take(3).map(|alias| format!(">{alias}")).collect();
        let more = if worker.aliases.len() > 3 { ", …" } else { "" };
        let picks = some.join(", ");
        Some(match &draft.repo {
            Some(repo) => format!("{name} has no {repo}: pick {picks}{more}"),
            None => format!("{name}: pick its folder: {picks}{more}"),
        })
    }

    /// The machine a task filed from the user's own line takes: its `%` tag's, if that worker
    /// can take it. Nothing else moves a task off this Mac by itself (plan rule 7).
    pub(super) fn tagged_machine(&self, draft: &Draft) -> Option<WorkerId> {
        draft.machine.as_ref().and_then(|_| self.machine_for(draft).machine)
    }
}

/// A `>name` left in the title: no folder of that name was found.
pub(super) fn not_found(title: &str) -> Option<String> {
    title.split_whitespace().find_map(|word| crate::compose::name(word, '>')).map(|name| format!(">{name}"))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::features::{Feature, Features};
    use crate::model::{Mode, Origin, Section};
    use crate::row_menu::{Item, MenuOf};
    use crate::runner::RunnerId;
    use crate::tasks::MAX_TAG;
    use crate::workers::{Access, Os, RECONNECTING, State, Vitals};

    pub(in crate::model) fn atlas() -> Worker {
        Worker {
            id: WorkerId(9),
            name: "atlas".into(),
            os: Os::Windows,
            arch: "x86_64".into(),
            link: Link::Up,
            runners: vec![RunnerId::Claude],
            aliases: vec!["app".into()],
            folders: 1,
            policy_rev: 1,
            vitals: None,
            offline_limit: 0,
            moves: true,
            gives: true,
            access: Default::default(),
            levels: true,
            raises: None,
            limits: false,
            host: None,
        }
    }

    fn show_machines(m: &mut Model) {
        if m.sidebar() != Some(crate::model::Section::Machines) {
            m.update(Action::ToggleSection { section: crate::model::Section::Machines });
        }
    }

    /// The user's Unpair… and its yes: the yes's effects.
    fn remove(m: &mut Model, worker: WorkerId) -> Vec<Effect> {
        show_machines(m);
        let ask = HostAsk::Remove(worker);
        m.update(Action::HostAsk { ask: Some(ask.clone()) });
        m.update(Action::HostDo { ask })
    }

    pub(in crate::model) fn paired() -> Model {
        let mut m = Model::default();
        m.update(Action::WorkerPaired { worker: atlas() }.sent_by(Origin::User));
        m
    }

    /// A task's row names the machine it is on, not a worktree here; its card names this Mac too, once one is paired.
    #[test]
    fn a_tasks_row_and_card_say_the_machine_it_is_on() {
        let mut m = paired();
        let there = on_atlas(&mut m, crate::workers::JobState::Running);
        let here = m.file("mine".into(), 3, crate::tasks::State::Captured);
        let machine = |m: &Model, id| {
            let rows = m.task_sections(2_000).into_iter().flat_map(|section| section.rows);
            (rows.filter(|row| row.id == id).find_map(|row| row.machine), m.card(id, 2_000).unwrap().machine)
        };
        assert_eq!(machine(&m, there), (Some("atlas".into()), Some("atlas".into())));
        assert_eq!(machine(&m, here), (None, Some("this Mac".into())));
        // Removed: it never ran on this Mac all the same.
        let gone = m.workers.remove(0);
        let removed = Some("a removed machine".to_string());
        assert_eq!((machine(&m, there), machine(&m, here)), ((removed.clone(), removed), (None, None)));
        m.workers.push(gone);
        let off = Features::all().with(Feature::Workers, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!((machine(&m, there), machine(&m, here)), ((None, None), (None, None)), "the flag off");
    }

    /// The Machine view: this Mac first, then each paired machine in Machines' order, a removed one last; each folds
    /// alone, apart from a project of its name.
    #[test]
    fn the_machine_view_groups_tasks_by_where_they_run() {
        use crate::list::ListRow;
        use crate::model::TasksView;
        use crate::tasks::State;
        let mut m = paired();
        let studio = Worker { id: WorkerId(4), name: "studio".into(), ..atlas() };
        m.update(Action::WorkerPaired { worker: studio }.sent_by(Origin::User));
        let on = [Some(7), Some(4), Some(9), None, None, Some(9)];
        let ids = on.map(|machine| {
            let id = m.file("a task".into(), 3, State::Captured);
            m.tasks.set_machine(id, machine.map(WorkerId));
            id
        });
        m.update(Action::TaskSetState { id: ids[4], state: State::Running });
        m.update(Action::TaskSetState { id: ids[5], state: State::Done });
        m.update(Action::ToggleSection { section: crate::model::Section::Tasks });
        let saved = m.update(Action::TasksView { view: TasksView::Machine });
        assert_eq!(saved, [Effect::SaveTasksView { view: TasksView::Machine }]);
        let name = |name: &str| Some(name.to_string());
        let (head, task) = (ListRow::Machine, ListRow::Task);
        let done = ListRow::MachineDone(name("atlas"));
        let rows = [
            head(None),
            task(ids[4]),
            task(ids[3]),
            head(name("atlas")),
            task(ids[2]),
            done.clone(),
            head(name("studio")),
            task(ids[1]),
            head(name("a removed machine")),
            task(ids[0]),
        ];
        assert_eq!(m.list_rows(), rows);
        let groups = m.machine_groups(0);
        assert_eq!((groups[1].bar.later, groups[1].done, groups[1].rows[0].machine.clone()), (1, 1, None));
        // `config.ts` is told the same place.
        let told = |m: &Model, id| {
            let all = m.own_list(&crate::model::config_ts::Ask::Tasks, 0, &Default::default()).unwrap();
            all.as_array().unwrap().iter().find(|task| task["id"] == id).unwrap()["machine"].clone()
        };
        assert_eq!(
            ids.map(|id| told(&m, id)),
            ["a removed machine", "studio", "atlas", "this Mac", "this Mac", "atlas"]
        );
        // ↵ on atlas's Done line opens it; on atlas itself folds it, and no project of that name.
        m.list = m.list_rows().iter().position(|row| *row == done);
        m.update(Action::ListChoose { axis: crate::layout::Axis::Right });
        assert_eq!(m.machine_groups(0)[1].done_rows.len(), 1);
        m.list = Some(3);
        m.update(Action::ListChoose { axis: crate::layout::Axis::Right });
        assert_eq!((m.list_rows()[4].clone(), m.folded_projects.len()), (head(name("studio")), 0));
        // The flag off: State, the pick kept for when it is on again.
        let off = Features::all().with(Feature::Workers, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!((m.tasks_shown(), m.tasks_view), (TasksView::State, TasksView::Machine));
        assert_eq!(told(&m, ids[2]), "this Mac");
        assert!(matches!(m.list_rows()[0], ListRow::Heading(_)));
    }

    /// `machines` lists this Mac, then each worker: its load while up, its started tasks, its
    /// folders by alias; none with the flag off.
    #[test]
    fn machines_lists_this_mac_then_each_worker_with_its_load_and_tasks() {
        let mut m = paired();
        let vitals = Vitals {
            cpu: 12,
            cores: vec![4, 255],
            memory: 50,
            ram: Some((9, 8)),
            disk: Some((40, 100)),
            on_battery: false,
            jobs: 1,
            at: 5,
        };
        m.update(
            Action::WorkerSaid { worker: WorkerId(9), said: Said::Vitals(vitals) }.sent_by(Origin::Worker(WorkerId(9))),
        );
        let (ran, waits, refused) = (
            m.file("ran".into(), 3, crate::tasks::State::Captured),
            m.file("waits".into(), 3, crate::tasks::State::Captured),
            m.file("refused".into(), 3, crate::tasks::State::Captured),
        );
        for id in [ran, waits, refused] {
            m.update(Action::TaskMachine { task: id, machine: Some(WorkerId(9)) }.sent_by(Origin::User));
        }
        // Listed: a job the worker has. Not: none sent, or one it refused.
        m.update(Action::TaskJob { task: ran, job: kept(crate::workers::JobState::Running) }.sent_by(Origin::System));
        m.update(Action::TaskJob { task: refused, job: kept(crate::workers::JobState::Gone) }.sent_by(Origin::System));
        // A worker's arch is its own text: a sentence or an address is not passed on.
        m.workers[0].arch = "10.0.0.7".into();
        let here = crate::status_bar::Usage {
            cpu: Some(3),
            cores: vec![3; 10],
            memory: Some(70),
            ram: Some((7, 10)),
            disk: Some((9, 10)),
            ..Default::default()
        };
        let listed = m.machines_listed(6, &here).expect("the flag is on");
        let json = serde_json::to_value(&listed).unwrap_or_default();
        let mac = &json[0];
        assert_eq!(
            (&mac["id"], &mac["name"], &mac["here"], &mac["os"]),
            (
                &serde_json::Value::Null,
                &serde_json::json!("this Mac"),
                &serde_json::json!(true),
                &serde_json::json!("macOS")
            )
        );
        assert_eq!(
            (&mac["state"], &mac["cpu"], &mac["disk"]["free"]),
            (&serde_json::json!("online"), &serde_json::json!(3), &serde_json::json!(9))
        );
        let atlas = &json[1];
        assert_eq!(
            (&atlas["id"], &atlas["name"], &atlas["state"]),
            (&serde_json::json!(1), &serde_json::json!("atlas"), &serde_json::json!("busy"))
        );
        assert_eq!(atlas["arch"], "unknown");
        assert_eq!(
            (&atlas["folders"], &atlas["runners"]),
            (&serde_json::json!(["app"]), &serde_json::json!(["claude"]))
        );
        assert_eq!(atlas["tasks"], serde_json::json!([{"id": ran, "title": "ran"}]), "running ones only");
        assert_eq!(
            (&atlas["cpu"], &atlas["memory"], &atlas["disk"]),
            (&serde_json::json!(12), &serde_json::json!(50), &serde_json::json!({"free": 40, "total": 100}))
        );
        let (ten, two) = (serde_json::json!(10), serde_json::json!(2));
        assert_eq!((&mac["cores"], &mac["ram"]), (&ten, &serde_json::json!({"used": 7, "total": 10})));
        assert_eq!((&atlas["cores"], &atlas["ram"]), (&two, &serde_json::json!({"used": 8, "total": 8})), "held to it");
        assert_eq!(m.workers[0].vitals.as_ref().map(|v| v.cores.clone()), Some(vec![4, 100]));
        // The Curtain's board: the same machines, their agents its rows'.
        let board = |m: &Model| m.curtain_machines(&m.curtain_board(""), 20, &here);
        let said: Vec<_> = board(&m).into_iter().map(|b| (b.name, b.away, b.cpu, b.memory, b.cores.len())).collect();
        let row = |name: &str, cpu, memory, cores| (name.to_string(), None, Some(cpu), Some(memory), cores);
        assert_eq!(said, [row("this Mac", 3, 70, 10), row("atlas", 12, 50, 2)]);
        let agents = |m: &Model| board(m).iter().map(|b| b.agents).collect::<Vec<_>>();
        let count = |m: &Model| m.curtain_board("").iter().map(|r| r.count).fold(0, |n, c| n + c.agents());
        // On atlas one at work and one that needs the user; here, one at work.
        let states = [(ran, crate::tasks::State::Running), (waits, crate::tasks::State::NeedsYou)];
        for (id, state) in states {
            m.tasks.list.iter_mut().filter(|t| t.id == id).for_each(|t| t.state = state);
        }
        m.file("here".into(), 3, crate::tasks::State::Running);
        assert_eq!((agents(&m), count(&m)), (vec![1, 2], 3));
        // Its machine removed: not this Mac's.
        let kept = std::mem::take(&mut m.workers);
        assert_eq!(agents(&m), [1]);
        m.workers = kept;
        // Lost with a job running: no load, a lease.
        m.workers[0].offline_limit = 60_000;
        m.update(Action::WorkerLost { worker: WorkerId(9), at: 10 }.sent_by(Origin::System));
        let lost = m.machines_listed(20, &here).expect("on");
        assert_eq!(
            (lost[1].state, lost[1].cpu, lost[1].disk, lost[1].lease_left),
            ("reconnecting", None, None, Some(59_990))
        );
        let lost = &board(&m)[1];
        assert_eq!((lost.away.as_deref(), lost.cpu, lost.cores.len()), (Some("reconnecting"), None, 0));
        m.update(
            Action::SetFeatures { features: Features::all().with(Feature::Workers, false) }.sent_by(Origin::System),
        );
        assert_eq!(m.machines_listed(20, &here), Err(workers::NO_WORKERS));
        assert!(board(&m).is_empty());
    }

    /// An agent's suggestion is a chip on its task, never a move: the user's pick moves it, with
    /// its repository's alias; a started task, or one already on a worker, takes none.
    #[test]
    fn an_agents_suggestion_is_a_chip_the_user_picks() {
        let mut m = paired();
        let app = crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
        m.repos.push(app);
        let id = m.file_line("fix it >app", Some(m.known.clone())).expect("filed");
        for origin in [Origin::Socket, Origin::System] {
            m.update(Action::TaskSuggest { task: id, machine: WorkerId(9) }.sent_by(origin));
        }
        let t = m.tasks.get(id).cloned().expect("kept");
        assert_eq!((t.machine, t.suggested, t.alias.as_deref()), (None, Some(WorkerId(9)), None), "nothing moved");
        assert_eq!(m.machine_chip(id), Some((WorkerId(9), "atlas".into(), false)));
        // No such worker: none.
        let other = m.file("b".into(), 3, crate::tasks::State::Captured);
        m.update(Action::TaskSuggest { task: other, machine: WorkerId(4) }.sent_by(Origin::Socket));
        assert_eq!(m.machine_chip(other), None);
        // Only the user's pick moves it; a client's is refused.
        m.update(Action::TaskMachine { task: id, machine: Some(WorkerId(9)) }.sent_by(Origin::Socket));
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), None);
        m.update(Action::TaskMachine { task: id, machine: Some(WorkerId(9)) }.sent_by(Origin::User));
        let t = m.tasks.get(id).cloned().expect("kept");
        assert_eq!((t.machine, t.alias.as_deref()), (Some(WorkerId(9)), Some("app")), "its repository's alias");
        assert_eq!(m.machine_chip(id), Some((WorkerId(9), "atlas".into(), true)));
        // Started: no chip, and no suggestion taken.
        m.tasks.started(id, Some(1_000));
        assert_eq!(m.machine_chip(id), None);
        let ran = m.file("c".into(), 3, crate::tasks::State::Captured);
        m.tasks.started(ran, Some(1_000));
        m.update(Action::TaskSuggest { task: ran, machine: WorkerId(9) }.sent_by(Origin::Socket));
        assert_eq!(m.tasks.get(ran).and_then(|t| t.suggested), None);
    }

    /// An agent on a worker is told of the workers, its own marked: no task's title, nothing of this Mac.
    #[test]
    fn an_agent_on_a_worker_is_told_of_the_workers_alone() {
        let mut m = paired();
        let ran = m.file("secret plan".into(), 3, crate::tasks::State::Captured);
        m.update(Action::TaskMachine { task: ran, machine: Some(WorkerId(9)) }.sent_by(Origin::User));
        m.update(Action::TaskJob { task: ran, job: kept(crate::workers::JobState::Running) }.sent_by(Origin::System));
        let here = crate::status_bar::Usage::default();
        let told = |m: &Model, there| {
            serde_json::to_value(m.machines_told(WorkerId(there), 6, &here).unwrap()).unwrap_or_default()
        };
        let mine = told(&m, 9);
        assert_eq!(mine.as_array().map(Vec::len), Some(1), "{mine}");
        assert_eq!(
            (&mine[0]["name"], &mine[0]["yours"], &mine[0]["folders"], &mine[0]["os"]),
            (&"atlas".into(), &true.into(), &serde_json::json!(["app"]), &"Windows".into())
        );
        assert!(!mine.to_string().contains("secret plan"), "{mine}");
        assert_eq!(told(&m, 8)[0]["yours"], false);
        let off = Features::all().with(Feature::Workers, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!(m.machines_told(WorkerId(9), 6, &here), Err(workers::NO_WORKERS));
    }

    /// A refusal says the same whether this Mac has the name or not, and never a name of its own.
    #[test]
    fn a_line_from_a_worker_is_refused_without_a_word_of_this_mac() {
        let mut m = paired();
        m.workers[0].aliases = vec!["app".into()];
        let repo = |name: &str| crate::repos::Repo {
            name: name.into(),
            path: format!("/code/{name}"),
            branch: None,
            worktrees: vec![],
        };
        m.update(Action::SetRepos { repos: vec![repo("app"), repo("secret")] }.sent_by(Origin::System));
        assert!(m.repo_of("secret").is_some() && m.repo_of("absent").is_none());
        let atlas = Some("atlas");
        assert_eq!(m.line_there("fix it >app @claude p1", atlas), Ok(()));
        assert_eq!(m.line_there("fix it >secret", None), Ok(()), "filed with no word of it");
        for machine in [None, atlas] {
            for tag in [">", "@", "$", "^", "#"] {
                let said = |name: &str| m.line_there(&format!("{tag}{name}"), machine);
                assert_eq!((said("secret").is_err(), said("secret")), (true, said("absent")), "{tag}");
            }
        }
        for tag in [">", ">app @"] {
            let said = |name: &str| m.line_there(&format!("fix it {tag}{name}"), atlas);
            let why = said("secret").unwrap_err();
            assert_eq!(Err(why.clone()), said("absent"));
            assert!(!why.contains("secret"), "{why}");
        }
        assert!(m.line_there("fix it >app", Some("zeus")).is_err());
        // A tag alone on the first line: read as the title or not by whether the name is known here.
        for name in ["secret", "absent"] {
            for end in ["\n", "\r\n", "\r"] {
                let said = m.line_there(&format!(">{name}{end}fix it >app @claude"), atlas);
                assert_eq!(said, Err("the line is one line: the rest goes in body".into()));
            }
        }
        // What it lets by, the filing's own check takes too, whatever other names are known here.
        for name in ["secret", "absent"] {
            let line = format!(">{name} fix it >app @claude");
            assert_eq!(
                (m.line_there(&line, atlas), m.suggest_check(&line, "atlas", &m.known)),
                (Ok(()), Ok(WorkerId(9)))
            );
        }
    }

    /// Unstarted tasks one agent there filed are bounded; one started or done makes room.
    #[test]
    fn an_agent_on_a_worker_files_no_flood() {
        let mut m = paired();
        let most = workers::MAX_FILED_THERE;
        let filed: Vec<_> = (0..most)
            .map(|n| {
                let id = m.file(format!("t{n}"), 3, crate::tasks::State::Captured);
                m.tasks.filed_by(id, Some(7));
                id
            })
            .collect();
        assert!(m.files_there(7, 0).is_err());
        assert_eq!(m.files_there(8, 0), Ok(()), "another's are its own");
        assert!(m.files_there(8, most).is_err(), "those on their way count");
        m.tasks.started(filed[0], Some(1_000));
        assert_eq!(m.files_there(7, 0), Ok(()));
    }

    /// `task_new`'s machine: a paired worker online that can take its repository, else why not.
    #[test]
    fn a_suggestion_names_an_online_worker_that_shares_the_repository() {
        let mut m = paired();
        m.workers[0].aliases = vec!["app".into()];
        m.repos.push(crate::repos::Repo {
            name: "web".into(),
            path: "/code/web".into(),
            branch: None,
            worktrees: vec![],
        });
        assert_eq!(m.suggest_check("fix it >app", "ATLAS", &m.known), Ok(WorkerId(9)));
        assert_eq!(m.suggest_check("fix it >web", "atlas", &m.known), Err("atlas has no web".into()));
        assert_eq!(m.suggest_check("fix it", "atlas", &m.known), Err("atlas needs a repository".into()));
        assert_eq!(
            m.suggest_check("fix it >app", "zeus", &m.known),
            Err("no machine named zeus: see `machines`".into())
        );
        m.update(Action::WorkerLost { worker: WorkerId(9), at: 0 }.sent_by(Origin::System));
        m.now = RECONNECTING;
        assert_eq!(m.suggest_check("fix it >app", "atlas", &m.known), Err("atlas is offline".into()));
        let off = Features::all().with(Feature::Workers, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!(m.suggest_check("fix it >app", "atlas", &m.known), Err(workers::NO_WORKERS.into()));
    }

    /// The dispatcher's new task on a machine: Ask (`Context::machines`) is told the workers; the
    /// machine is checked, shown in the proposal, and the task filed on it only once the user sent
    /// it (`AskRouted`, the shell's, once). A device's say names none.
    #[test]
    fn the_dispatchers_task_runs_on_the_machine_the_user_sent_it_to() {
        use super::super::remote_say::{Context, Decision};
        let mut m = paired();
        let app = crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![app] }.sent_by(Origin::System));
        let ask = Context { machines: true, ..Context::default() };
        let plain = |s: &str| s.to_string();
        let input = m.remote_say_input("build it on atlas", &ask, super::super::ask_bar::USER, &plain);
        assert!(input.contains("machines: atlas (Windows, online; folders: app)"), "{input}");
        let device = m.remote_say_input("build it", &Context::default(), super::super::ask_bar::USER, &plain);
        assert!(!device.contains("machines:"), "{device}");
        let answer = |machine: &str, repo: &str| {
            format!(
                r#"{{"do":"new_task","title":"Build it","text":"build it on atlas","repo":"{repo}","machine":"{machine}"}}"#
            )
        };
        let decide = |m: &Model, a: &str, c: &Context| {
            m.remote_say_decide(a, "build it on atlas", c, super::super::ask_bar::USER).0
        };
        let nothing = |why: &str| Decision::Nothing { why: why.into() };
        assert_eq!(decide(&m, &answer("zeus", "app"), &ask), nothing("no machine of that name"));
        assert_eq!(decide(&m, &answer("atlas", "web"), &ask), nothing("no repository of that name"));
        assert_eq!(
            decide(&m, &answer("atlas", "app"), &Context::default()),
            nothing("no machine of that name"),
            "a device's"
        );
        let checked = decide(&m, &answer("ATLAS", "app"), &ask);
        assert!(matches!(&checked, Decision::NewTask { machine: Some(name), .. } if name == "atlas"), "{checked:?}");
        // Always a proposal, even in the user's own words: "not on atlas" names it too.
        let at_once =
            m.remote_say_decide(&answer("atlas", "app"), "build it on atlas", &ask, super::super::ask_bar::USER);
        assert!(!at_once.1, "{at_once:?}");
        assert_eq!(
            m.ask_proposal_what(&checked).0,
            "Start task: Build it in app on atlas, in a worktree if one can be made"
        );
        // Carried out on the user's Send: filed by the shell, then routed once.
        let mut effects = Vec::new();
        m.ask_bar_carry_for_test(checked, &mut effects);
        let route = match effects.as_slice() {
            [Effect::AskFile { route, .. }] => *route,
            other => panic!("{other:?}"),
        };
        let line = |m: &mut Model, line: &str| {
            let (known, line) = (m.known.clone(), line.into());
            m.update(Action::TaskFromLine { line, known, open: false, body: None, by: None }.sent_by(Origin::System));
            m.line_filed.expect("filed")
        };
        let id = line(&mut m, ">app Build it");
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), None, "filed here first");
        m.update(Action::AskRouted { route }.sent_by(Origin::Socket));
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), None, "the shell's alone");
        m.update(Action::AskRouted { route }.sent_by(Origin::System));
        let t = m.tasks.get(id).cloned().expect("kept");
        assert_eq!((t.machine, t.alias.as_deref()), (Some(WorkerId(9)), Some("app")));
        let again = line(&mut m, ">app again");
        m.update(Action::AskRouted { route }.sent_by(Origin::System));
        assert_eq!(m.tasks.get(again).and_then(|t| t.machine), None, "a route is taken once");
    }

    /// A task asked for while this Mac is busy is offered to the worker with the most room; the words,
    /// a free Mac or a worker with no room start it here at once.
    #[test]
    fn a_busy_mac_offers_a_dispatched_task_to_a_worker_with_room() {
        use super::super::remote_say::{Context, Decision};
        let mut m = paired();
        let app = crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
        m.update(Action::SetRepos { repos: vec![app] }.sent_by(Origin::System));
        let vitals =
            |cpu| Vitals { cpu, cores: vec![], memory: 40, ram: None, disk: None, on_battery: false, jobs: 1, at: 5 };
        let says = |m: &mut Model, cpu| {
            let said = Said::Vitals(vitals(cpu));
            m.update(Action::WorkerSaid { worker: WorkerId(9), said }.sent_by(Origin::Worker(WorkerId(9))));
        };
        let load = |m: &mut Model, cpu, by| {
            m.update(Action::HereLoad { cpu: Some(cpu), memory: Some(50), settings: Default::default() }.sent_by(by))
        };
        let went = |m: &Model, words: &str| {
            let answer = format!(r#"{{"do":"new_task","title":"{words}","text":"{words}","repo":"app"}}"#);
            let ask = Context { machines: true, ..Context::default() };
            match m.ask_decide(&answer, words, &ask, false) {
                (Decision::NewTask { machine, .. }, at_once, offered)
                    if at_once == machine.is_none() && offered == machine.is_some() =>
                {
                    machine
                }
                other => panic!("{other:?}"),
            }
        };
        says(&mut m, 12);
        assert_eq!(went(&m, "fix the build"), None, "its load not read");
        load(&mut m, 95, Origin::Socket);
        assert_eq!(went(&m, "fix the build"), None, "only the shell reads it");
        load(&mut m, 40, Origin::System);
        assert_eq!(went(&m, "fix the build"), None, "room here");
        load(&mut m, 95, Origin::System);
        assert_eq!(went(&m, "fix the build").as_deref(), Some("atlas"));
        // Made a task before any answer: to it only on their yes too, and the answer, late, takes no part.
        let answers = |id, answer: &str| {
            Action::AskBarRouted { id, answer: Ok(answer.into()), given: Default::default() }.sent_by(Origin::System)
        };
        m.update(Action::AskBarSubmit { text: "fix the build in app".into() }.sent_by(Origin::User));
        m.update(answers(1, r#"{"do":"reply","text":"Which one?"}"#));
        m.ask_bar_listen();
        m.update(Action::AskBarSubmit { text: "the nightly one".into() }.sent_by(Origin::User));
        let make = Action::AskBarOffer { ask: 2, offer: super::super::ask_bar::Offer::Task };
        assert_eq!(m.update(make.sent_by(Origin::User)), []);
        m.update(answers(2, "{}"));
        // All it sends is seen before the yes, and none of it is called the dispatcher's.
        let lines = m.ask_slip().unwrap().lines;
        let all = |line: &crate::board::Line| line.text.contains("fix the build") && line.text.contains("nightly one");
        assert!(lines.iter().any(all), "{lines:?}");
        assert!(lines.iter().any(|line| line.text == crate::dispatch::UNANSWERED), "{lines:?}");
        assert!(lines.iter().all(|line| line.quiet != "its words, not yours"), "{lines:?}");
        m.ask_bar_keep(&mut Vec::new());
        let kept = m.dispatches[0].clone();
        assert_eq!(kept.answered, None);
        assert!(matches!(&kept.proposal, Some(Decision::NewTask { machine: Some(m), .. }) if m == "atlas"));
        m.update(Action::AskTaskAnswer { task: kept.task, send: true }.sent_by(Origin::User));
        m.update(Action::AskTaskFiled { ask: 2, task: kept.task }.sent_by(Origin::System));
        let mut rows = Vec::new();
        m.dispatch_rows(&Subject::Task(kept.task), &crate::transcript::Transcript::default(), &mut rows);
        assert!(
            matches!(&rows[..], [crate::chat_page::Row::Board { board, .. }] if board.meta == "your words"),
            "{rows:?}"
        );
        (m.ask_bar, m.dispatches) = (None, Vec::new());
        m.tasks.list.retain(|task| task.id != kept.task);
        for kept in [
            "fix the build here",
            "fix the build, not on atlas",
            "fix the build, keep it off atlas",
            "fix the build, not on another machine",
        ] {
            assert_eq!(went(&m, kept), None, "{kept}");
        }
        // One of its tasks is in that checkout already: never two agents in one.
        let id = m.tasks.add("Made-up".into(), 3, crate::tasks::State::Triaged);
        m.tasks.get_mut(id).expect("made").repo = Some("/code/app".into());
        m.tasks.set_machine(id, Some(WorkerId(9)));
        assert_eq!(went(&m, "fix the build"), None, "its checkout is taken");
        m.tasks.set_state(id, crate::tasks::State::Done);
        let ask = Context { machines: true, ..Context::default() };
        // A proposal for another reason says the machine too, before the yes.
        m.saved_agents = vec![crate::agents::Saved::new("Bob".into(), None, None, "be brief")];
        let picked = r#"{"do":"new_task","title":"fix the build","text":"fix the build","repo":"app","agent":"Bob"}"#;
        let (held, at_once, _) = m.ask_decide(picked, "fix the build", &ask, false);
        assert!(!at_once && matches!(held, Decision::NewTask { machine: Some(_), .. }), "{held:?}");
        let input = m.remote_say_input("x", &ask, super::super::ask_bar::USER, &|s: &str| s.to_string());
        assert!(input.contains("this Mac: cpu 95%, memory 50%, 0 agents running\n"), "{input}");
        assert!(input.contains("cpu 12%, memory 40%, 1 jobs; folders: app)"), "{input}");
        // In no repository: never by itself on a worker of full access.
        m.workers[0].set_full(true);
        let answer = r#"{"do":"new_task","title":"plan it","text":"plan it"}"#;
        let (decision, ..) = m.ask_decide(answer, "plan it", &ask, false);
        assert!(matches!(decision, Decision::NewTask { machine: None, .. }), "{decision:?}");
        m.workers[0].set_full(false);
        says(&mut m, 80);
        assert_eq!(went(&m, "fix the build"), None, "no room there");
        let off = Features::all().with(Feature::Workers, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        says(&mut m, 12);
        assert_eq!(went(&m, "fix the build"), None, "the flag off");
    }

    /// The offer to move is a question: ↵ starts it there, Start here on this Mac in a new worktree; a
    /// machine that filled up meanwhile starts it here, on the card or kept in Needs you.
    #[test]
    fn a_task_moves_to_another_machine_only_on_the_users_yes() {
        use super::super::ask_bar::{ARM_MS, Offer};
        let vitals = |cpu| {
            let (cores, ram, disk) = (vec![], None, None);
            let said = Said::Vitals(Vitals { cpu, cores, memory: 40, ram, disk, on_battery: false, jobs: 0, at: 5 });
            Action::WorkerSaid { worker: WorkerId(9), said }.sent_by(Origin::Worker(WorkerId(9)))
        };
        let answer = r#"{"do":"new_task","title":"fix the build","text":"fix the build","repo":"app"}"#;
        let asked = || {
            let mut m = paired();
            let repo =
                crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![] };
            m.update(Action::SetRepos { repos: vec![repo] }.sent_by(Origin::System));
            m.repo_dirs.worktrees = Some("/wt".into());
            m.update(vitals(12));
            m.update(
                Action::HereLoad { cpu: Some(95), memory: Some(50), settings: Default::default() }
                    .sent_by(Origin::System),
            );
            m.update(Action::AskBarOpen.sent_by(Origin::User));
            m.update(Action::AskBarSubmit { text: "fix the build".into() }.sent_by(Origin::User));
            let given = crate::dispatch::Given::default();
            let routed = Action::AskBarRouted { id: 1, answer: Ok(answer.into()), given }.sent_by(Origin::System);
            assert_eq!(m.update(routed), [], "nothing filed yet");
            m
        };
        let armed = |m: &mut Model| {
            m.update(Action::Tick { now: 1_000 }.sent_by(Origin::System));
            m.update(Action::Tick { now: 1_000 + ARM_MS }.sent_by(Origin::System));
        };
        // Files it, as the shell does; its machine, and whether it is for a new worktree.
        let filed = |m: &mut Model, effects: Vec<Effect>| {
            let Some(Effect::AskFile { line, route, .. }) =
                effects.iter().find(|e| matches!(e, Effect::AskFile { .. }))
            else {
                panic!("nothing filed: {effects:?}")
            };
            let (line, known) = (line.clone(), Default::default());
            m.update(Action::TaskFromLine { line, known, open: false, body: None, by: None }.sent_by(Origin::System));
            m.update(Action::AskRouted { route: *route }.sent_by(Origin::System));
            let task = m.tasks.list.iter().max_by_key(|t| t.id).expect("filed");
            (task.machine, task.fresh.is_some())
        };
        let here = |m: &mut Model| m.update(Action::AskBarOffer { ask: 1, offer: Offer::Here }.sent_by(Origin::User));

        let mut m = asked();
        let slip = m.ask_slip().expect("a card");
        assert_eq!((slip.status.as_str(), slip.verb), ("This Mac is busy. Start it on another?", "Start there"));
        assert_eq!((slip.held, slip.offers), (true, vec!["here"]));
        assert_eq!(
            slip.lines.last().map(|l| l.text.as_str()),
            Some("Start task: fix the build in app on atlas, in a worktree if one can be made")
        );
        assert_eq!(here(&mut m), [], "not armed: a click on its way");
        armed(&mut m);
        let sent = m.update(Action::AskBarConfirm.sent_by(Origin::User));
        assert_eq!(filed(&mut m, sent), (Some(WorkerId(9)), false));

        let mut m = asked();
        armed(&mut m);
        let sent = here(&mut m);
        assert_eq!(filed(&mut m, sent), (None, true));

        // It filled up before the yes.
        let mut m = asked();
        armed(&mut m);
        m.update(vitals(90));
        let sent = m.update(Action::AskBarConfirm.sent_by(Origin::User));
        assert_eq!(filed(&mut m, sent), (None, true));

        // Left alone, it waits in Needs you with the same choice.
        let mut m = asked();
        m.update(Action::Tick { now: 1_000 }.sent_by(Origin::System));
        m.update(Action::Tick { now: 90_000 }.sent_by(Origin::System));
        let task = m.dispatches.first().expect("kept").task;
        assert!(m.ask_preamble(task).is_some_and(|p| p.here && p.proposal.is_some()));
        let sent = here(&mut m);
        assert_eq!(filed(&mut m, sent), (None, true));

        // Make it a task asks too.
        let mut m = asked();
        m.update(Action::AskBarSubmit { text: "fix the build".into() }.sent_by(Origin::User));
        let none = Ok(r#"{"do":"none","why":"Made up."}"#.into());
        let given = crate::dispatch::Given::default();
        m.update(Action::AskBarRouted { id: 2, answer: none, given }.sent_by(Origin::System));
        m.ask_bar.as_mut().expect("a card").context.repo = Some("app".into());
        assert_eq!(m.update(Action::AskBarOffer { ask: 2, offer: Offer::Task }.sent_by(Origin::User)), []);
        assert_eq!(m.ask_slip().expect("a card").offers, ["here"]);

        // Words that only mention the machine ask for no move: the same question, and the same room check.
        let mention = "fix the atlas config in app";
        let mut m = asked();
        m.update(Action::AskBarSubmit { text: mention.into() }.sent_by(Origin::User));
        let given = crate::dispatch::Given::default();
        let none = Ok(r#"{"do":"reply","text":"Made up."}"#.into());
        m.update(Action::AskBarRouted { id: 2, answer: none, given: given.clone() }.sent_by(Origin::System));
        m.ask_bar.as_mut().expect("a card").context.repo = Some("app".into());
        assert_eq!(m.update(Action::AskBarOffer { ask: 2, offer: Offer::Task }.sent_by(Origin::User)), []);
        assert_eq!(m.ask_slip().expect("a card").offers, ["here"]);
        armed(&mut m);
        m.update(vitals(90));
        let sent = m.update(Action::AskBarConfirm.sent_by(Origin::User));
        assert_eq!(filed(&mut m, sent), (None, true), "it filled up");

        // The router's machine: its yes is never this Mac's, and no Start here where it cannot start.
        let routed = |repo: &str| {
            let mut m = asked();
            m.workers[0].set_full(true);
            m.workers[0].aliases.push("infra".into());
            m.update(vitals(90));
            m.update(Action::AskBarSubmit { text: "clean up on the Windows box".into() }.sent_by(Origin::User));
            let answer = format!(
                r#"{{"do":"new_task","title":"clean up","text":"clean up on the Windows box","machine":"atlas"{repo}}}"#
            );
            let given = crate::dispatch::Given::default();
            m.update(Action::AskBarRouted { id: 2, answer: Ok(answer), given }.sent_by(Origin::System));
            armed(&mut m);
            m
        };
        let mut m = routed("");
        let slip = m.ask_slip().expect("a card");
        assert_eq!((slip.status.as_str(), slip.offers), ("Start it on another machine?", vec!["here"]));
        assert!(
            slip.lines.iter().any(|l| l.text.ends_with("clean up on atlas, in its home folder")),
            "{:?}",
            slip.lines
        );
        let sent = m.update(Action::AskBarConfirm.sent_by(Origin::User));
        assert_eq!(filed(&mut m, sent).0, Some(WorkerId(9)), "busy, but asked for");
        let mut m = routed(r#","repo":"infra""#);
        assert_eq!(m.ask_slip().expect("a card").offers, Vec::<&str>::new(), "only atlas has it");
        let stay = Action::AskBarOffer { ask: 2, offer: Offer::Here }.sent_by(Origin::User);
        assert_eq!(m.update(stay), []);
        assert!(m.ask_bar().is_some_and(|bar| bar.proposal.is_some()), "still there to send");
    }

    /// At this Mac's limit, not busy, Ask offers a machine too, while that one is under its own.
    #[test]
    fn at_the_limit_here_a_machine_under_its_own_is_offered() {
        let asks = |m: &mut Model| {
            m.update(Action::AskBarOpen.sent_by(Origin::User));
            m.update(Action::AskBarSubmit { text: "fix the build".into() }.sent_by(Origin::User));
            let id = m.ask_bar.as_ref().and_then(|bar| bar.asked.as_ref()).expect("asked").id;
            let answer = Ok(r#"{"do":"new_task","title":"fix the build","text":"fix the build","repo":"app"}"#.into());
            let given = crate::dispatch::Given::default();
            m.update(Action::AskBarRouted { id, answer, given }.sent_by(Origin::System));
            m.ask_slip().map(|slip| slip.status)
        };
        let full = || {
            let mut m = paired();
            m.update(Action::SetRepos { repos: vec![repo("app")] }.sent_by(Origin::System));
            let (cores, ram, disk) = (vec![], None, None);
            m.workers[0].vitals =
                Some(Vitals { cpu: 12, cores, memory: 40, ram, disk, on_battery: false, jobs: 0, at: 5 });
            (m.later.read, m.limits.working) = (true, 1);
            let here = m.tasks.add("here".into(), 3, crate::tasks::State::Running);
            m.agents.push(Subject::Task(here));
            let there = m.tasks.add("there".into(), 3, crate::tasks::State::Running);
            m.tasks.set_machine(there, Some(WorkerId(9)));
            let task = m.tasks.get_mut(there).expect("filed");
            task.repo = Some("/code/app".into());
            task.job =
                Some(super::super::sending::tests::job(crate::workers::JobState::Running, Some("ottospace/there")));
            m
        };
        let offer = Some("This Mac is at its limit. Start it on another?".to_string());
        let mut m = full();
        assert_eq!(asks(&mut m), offer, "a second task in one repository: the first has its own worktree");
        assert_eq!(m.ask_slip().map(|slip| slip.stay), Some("Wait in line"));
        m.limits.working = 2;
        assert_eq!(m.ask_slip().map(|slip| slip.stay), Some("Start here"));
        // A P2 waits for the free place: a P1 would start here, a P3 would not.
        let waits = m.tasks.add("waits".into(), 2, crate::tasks::State::Captured);
        m.tasks.get_mut(waits).expect("filed").later = Some(crate::later::Later::room(None));
        assert_eq!(m.ask_slip().map(|slip| slip.stay), Some("Wait in line"));
        assert!(m.no_room(Some("app"), None) && !m.no_room(Some("app"), Some(1)));
        let mut m = full();
        let there = m.tasks.list.iter_mut().find(|t| t.machine.is_some()).expect("filed");
        there.job.as_mut().expect("its job").branch = None;
        assert_ne!(asks(&mut m), offer, "none could be made for it: they would share a checkout");
        let mut m = full();
        m.workers_reach.max_running_tasks = [("atlas".to_string(), 1)].into();
        assert_ne!(asks(&mut m), offer, "at its own limit");
        let mut m = full();
        m.limits.working = 2;
        assert_ne!(asks(&mut m), offer, "room here");
    }

    /// A repository named by its worktree is that repository's checkout on the worker: taken is taken.
    #[test]
    fn a_worktrees_name_finds_the_workers_checkout_taken() {
        let mut m = paired();
        let worktrees =
            vec![crate::repos::Worktree { name: "feature".into(), path: "/wt/f".into(), branch: None, locked: false }];
        let app = crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees };
        m.update(Action::SetRepos { repos: vec![app] }.sent_by(Origin::System));
        let id = m.tasks.add("Made-up".into(), 3, crate::tasks::State::Triaged);
        m.tasks.get_mut(id).expect("made").repo = Some("/code/app".into());
        m.tasks.set_machine(id, Some(WorkerId(9)));
        assert!(m.works_in(WorkerId(9), "feature") && m.works_in(WorkerId(9), "app"));
    }

    fn kept(state: crate::workers::JobState) -> Option<crate::workers::Job> {
        let (id, runner, alias, prompt) = ("j".into(), "claude".into(), "app".into(), "fix it".into());
        Some(crate::workers::Job {
            id,
            worker: WorkerId(9),
            runner,
            model: None,
            alias,
            prompt,
            policy_rev: 1,
            effort: None,
            told: None,
            work: None,
            own: None,
            access: None,
            branch: None,
            stage: state,
            stopped: false,
        })
    }

    /// A started task of atlas's, its job kept as `state`.
    pub(in crate::model) fn on_atlas(m: &mut Model, state: crate::workers::JobState) -> TaskId {
        let id = m.file("fix it".into(), 3, crate::tasks::State::Captured);
        m.tasks.set_folder(id, Some("/code/app".into()));
        m.tasks.set_machine(id, Some(WorkerId(9)));
        m.tasks.started(id, Some(1_000));
        m.update(Action::TaskJob { task: id, job: kept(state) }.sent_by(Origin::System));
        id
    }

    fn starts(effects: &[Effect]) -> bool {
        effects.iter().any(|e| matches!(e, Effect::StartAgent { .. }))
    }

    /// Read before the workers are; once they are, one no longer paired is dropped.
    #[test]
    fn a_machines_open_row_is_open_again_after_a_restart() {
        let mut m = paired();
        m.update(Action::MachineOpen { worker: WorkerId(9) }.sent_by(Origin::User));
        let mut file = m.layout_file(&[], &[], 0);
        assert_eq!(file.machines_open, [WorkerId(9)]);
        file.machines_open.push(WorkerId(7));
        let mut back = Model::default();
        let restore = Action::RestoreLayout { layout: Box::new(file), gone: Vec::new(), home: None, launch: false };
        back.update(restore.sent_by(Origin::System));
        assert_eq!(back.machines_open, [WorkerId(9), WorkerId(7)]);
        back.update(Action::WorkersRestore { workers: m.workers, jobs: Vec::new() }.sent_by(Origin::System));
        assert_eq!(back.machines_open, [WorkerId(9)]);
    }

    /// A machine's row lists its tasks as Tasks does, and counts them while closed; one's menu opens there too.
    #[test]
    fn a_machines_row_lists_its_tasks_as_the_tasks_section_does() {
        use crate::list::ListRow;
        use crate::tasks::State;
        use crate::workers::JobState;
        let at = WorkerId(9);
        let mut m = paired();
        assert_eq!((m.machine_counts(at), m.tasks_there(at, 1)), (None, vec![]));
        let on = |m: &mut Model, state| {
            let id = on_atlas(m, JobState::Running);
            m.tasks.set_state(id, state);
            id
        };
        let later = on(&mut m, State::Parked);
        let done = on(&mut m, State::Done);
        let runs = on(&mut m, State::Running);
        let asks = on(&mut m, State::NeedsYou);
        let here = m.file("here".into(), 3, State::Running);
        let ids = |m: &Model| m.tasks_there(at, 1).iter().map(|row| row.id).collect::<Vec<_>>();
        assert_eq!(ids(&m), [asks, runs, later], "most urgent first, none done, none of this Mac's");
        assert!(m.tasks_there(at, 1).iter().all(|row| row.machine.is_none()), "its machine is over it");
        assert_eq!(m.machine_counts(at).as_deref(), Some("1 needs you · 1 running · 1 later"));
        m.open_section(crate::model::Section::Machines, &mut Vec::new());
        let menu = |m: &mut Model, id| {
            m.row_menu_open(MenuOf::Row(ListRow::Task(id)), None, false);
            m.row_menu.take().is_some()
        };
        assert!(!menu(&mut m, runs), "its row is closed");
        m.update(Action::MachineOpen { worker: at }.sent_by(Origin::User));
        assert!(menu(&mut m, runs) && !menu(&mut m, done) && !menu(&mut m, here));
        // Its name is typed there, and goes with its row.
        let naming = |m: &Model| matches!(m.inline_input, Some(crate::inline_input::InlineInput::Task { .. }));
        let rename = |m: &mut Model| {
            m.row_menu_open(MenuOf::Row(ListRow::Task(runs)), None, false);
            let at = m.row_menu().unwrap().1.iter().position(|item| *item == Item::Rename).unwrap();
            m.update(Action::RowMenuChoose { index: Some(at) }.sent_by(Origin::User));
        };
        rename(&mut m);
        assert!(naming(&m));
        m.update(Action::MachineOpen { worker: at }.sent_by(Origin::User));
        assert!(!naming(&m), "its row is closed");
    }

    /// *Run here*: the user's alone, offered only while the worker cannot have the job (its
    /// `Start` never written, or the worker said it has none), so a lost `Accepted` never means
    /// two runs. The task then runs here, once its worker's conversation has ended.
    #[test]
    fn run_here_is_offered_only_while_the_worker_cannot_have_the_job() {
        use crate::workers::JobState;
        let mut m = paired();
        let id = on_atlas(&mut m, JobState::Sent);
        assert!(!m.run_here(id), "written: the worker may have it");
        assert!(m.update(Action::RunHere { task: id }.sent_by(Origin::User)).is_empty());
        m.update(Action::TaskJob { task: id, job: kept(JobState::Gone) }.sent_by(Origin::Socket));
        assert!(!m.run_here(id), "only Taloplex says what the worker has");
        m.update(Action::TaskJob { task: id, job: kept(JobState::Gone) }.sent_by(Origin::System));
        assert!(m.run_here(id));
        m.update(Action::RunHere { task: id }.sent_by(Origin::Socket));
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), Some(WorkerId(9)), "the user's alone");
        let effects = m.update(Action::RunHere { task: id }.sent_by(Origin::User));
        assert!(effects.iter().any(|e| matches!(e, Effect::WorkerJobDrop(t) if *t == id)), "{effects:?}");
        assert!(starts(&effects), "nothing runs it there: here at once {effects:?}");
        let task = m.tasks.get(id).cloned().expect("kept");
        assert_eq!((task.machine, task.job), (None, None));
        // Never written, its worker's conversation still open: here once that has ended.
        let mut m = paired();
        let id = on_atlas(&mut m, JobState::Unsent);
        m.agents.push(Subject::Task(id));
        let effects = m.update(Action::RunHere { task: id }.sent_by(Origin::User));
        assert!(!starts(&effects) && effects.iter().any(|e| matches!(e, Effect::WorkerJobDrop(_))));
        let effects = m.update(Action::AgentExited { task: Subject::Task(id) }.sent_by(Origin::System));
        assert!(starts(&effects), "{effects:?}");
        // Stopped meanwhile: it stays stopped.
        let mut m = paired();
        let id = on_atlas(&mut m, JobState::Unsent);
        m.agents.push(Subject::Task(id));
        m.update(Action::RunHere { task: id }.sent_by(Origin::User));
        m.update(Action::TaskStop { id: Subject::Task(id) }.sent_by(Origin::User));
        let effects = m.update(Action::AgentExited { task: Subject::Task(id) }.sent_by(Origin::System));
        assert!(!starts(&effects), "{effects:?}");
    }

    /// Not offered for a task this Mac has no folder for (it would run in the home folder), one
    /// done, or a job the user stopped. A started task with no job kept: its `Start` was never
    /// written (the shell writes one only once kept), so offered once its conversation ended.
    #[test]
    fn run_here_needs_a_folder_here_and_a_task_still_to_do() {
        use crate::workers::JobState;
        let mut m = paired();
        let id = on_atlas(&mut m, JobState::Unsent);
        assert!(m.run_here(id));
        m.tasks.set_folder(id, None);
        assert!(!m.run_here(id), "no folder here");
        let id = on_atlas(&mut m, JobState::Gone);
        m.tasks.set_state(id, crate::tasks::State::Done);
        assert!(!m.run_here(id), "done");
        let id = on_atlas(&mut m, JobState::Unsent);
        let stopped = crate::workers::Job { stopped: true, ..kept(JobState::Unsent).expect("kept") };
        m.update(Action::TaskJob { task: id, job: Some(stopped) }.sent_by(Origin::System));
        assert!(!m.run_here(id), "stopped");
        let id = on_atlas(&mut m, JobState::Unsent);
        m.update(Action::TaskJob { task: id, job: None }.sent_by(Origin::System));
        assert!(m.run_here(id), "none kept: never written");
        m.agents.push(Subject::Task(id));
        assert!(!m.run_here(id), "its conversation still open");
    }

    /// After a quit, a kept job is taken up again once its worker is listed: its `Start` again
    /// (the same job, run once there); one the worker has none of is not.
    #[test]
    fn a_kept_job_is_taken_up_again_once_its_worker_is_listed() {
        use crate::workers::JobState;
        let mut m = paired();
        let sent = on_atlas(&mut m, JobState::Unsent);
        let gone = on_atlas(&mut m, JobState::Gone);
        let done = on_atlas(&mut m, JobState::Running);
        m.tasks.set_state(done, crate::tasks::State::Done);
        let stopped = on_atlas(&mut m, JobState::Running);
        let job = crate::workers::Job { stopped: true, ..kept(JobState::Running).expect("kept") };
        m.update(Action::TaskJob { task: stopped, job: Some(job) }.sent_by(Origin::System));
        let effects =
            m.update(Action::WorkersRestore { workers: vec![atlas()], jobs: Vec::new() }.sent_by(Origin::System));
        let started: Vec<&Subject> = (effects.iter())
            .filter_map(|e| if let Effect::StartAgent { task, .. } = e { Some(task) } else { None })
            .collect();
        assert_eq!(started, [&Subject::Task(sent)], "not one gone, done or stopped: {effects:?}");
        assert_eq!(m.agent_start(&Subject::Task(gone)), None, "its worker has none: Run here, the user's");
    }

    /// Atlas's task `was` at the quit, its job taken up again after it.
    fn taken_up(was: crate::tasks::State) -> (Model, TaskId) {
        let mut m = paired();
        let id = on_atlas(&mut m, crate::workers::JobState::Running);
        m.tasks.set_state(id, was);
        let restore = Action::WorkersRestore { workers: vec![atlas()], jobs: Vec::new() };
        assert!(starts(&m.update(restore.sent_by(Origin::System))));
        let task = Subject::Task(id);
        m.update(Action::AgentStarted { task, session: None, at: 2 }.sent_by(Origin::System));
        (m, id)
    }

    /// Its turn over at the quit, a job taken up again stays as it was: its machine replays only what was not heard,
    /// so nothing would end a turn begun here. One at work then is at work.
    #[test]
    fn a_job_taken_up_again_at_rest_stays_so_and_one_at_work_runs() {
        use crate::tasks::State;
        use crate::transcript::{Event, Outcome};
        for (was, working) in [(State::NeedsYou, 0), (State::Parked, 0), (State::Running, 1)] {
            let (mut m, id) = taken_up(was);
            let counts = |m: &Model| (m.tasks.get(id).unwrap().state, m.agents().working, m.at_work_on(WorkerId(9)));
            assert_eq!(counts(&m), (was, working, working));
            // What its machine says next moves it on.
            let mut said = |event| {
                let task = Subject::Task(id);
                m.update(Action::AgentEvents { task, events: vec![event], at: 3 }.sent_by(Origin::System));
                counts(&m)
            };
            assert_eq!(said(Event::TurnStarted), (State::Running, 1, 1));
            assert_eq!(said(Event::TurnFinished { outcome: Outcome::Completed }), (State::NeedsYou, 0, 0));
        }
    }

    /// A card open at the quit comes again, its turn's start not: answered, its turn goes on, whatever a subtask
    /// replayed before it does.
    #[test]
    fn a_card_open_at_the_quit_is_answered_into_its_turn() {
        use crate::tasks::State;
        use crate::transcript::{Event, Outcome, Status};
        for subtask in [false, true] {
            let (mut m, id) = taken_up(State::NeedsYou);
            let mut said = |event| {
                let task = Subject::Task(id);
                m.update(Action::AgentEvents { task, events: vec![event], at: 3 }.sent_by(Origin::System));
                (m.tasks.get(id).unwrap().state, m.at_work_on(WorkerId(9)))
            };
            if subtask {
                said(Event::Subtask { id: Some("s".into()), description: Default::default() });
            }
            assert_eq!(said(crate::model::chat::tests::card(1, false)), (State::NeedsYou, 0));
            assert_eq!(said(Event::PermissionClosed { ticket: 1 }), (State::Running, 1));
            if subtask {
                let (id, status) = (Some("s".into()), Status::Completed);
                assert_eq!(said(Event::SubtaskEnded { id, status, summary: Default::default() }), (State::Running, 1));
            }
            assert_eq!(said(Event::TurnFinished { outcome: Outcome::Completed }), (State::NeedsYou, 0));
        }
    }

    /// The tasks folder may be shared: a job named in a task's file is never read, so it sends
    /// nothing to a worker. Only the shell's own record (`workers/jobs.json`) is taken up.
    #[test]
    fn a_job_a_task_file_names_is_never_sent_only_one_kept_here() {
        use crate::workers::JobState;
        let mut m = paired();
        let id = on_atlas(&mut m, JobState::Unsent);
        let mut file = m.tasks.get(id).expect("filed").file_json();
        assert!(file.get("job").is_none(), "never written: {file}");
        file["job"] = serde_json::to_value(kept(JobState::Unsent)).expect("json");
        let read: crate::tasks::Task = serde_json::from_value(file).expect("a task");
        assert_eq!(read.job, None, "never read");
        // After a quit: the task as read, its job not.
        let mut m = paired();
        m.update(Action::RestoreTasks { tasks: vec![read], floor: 0 }.sent_by(Origin::System));
        let restore = |jobs| Action::WorkersRestore { workers: vec![atlas()], jobs }.sent_by(Origin::System);
        assert!(!starts(&m.update(restore(Vec::new()))), "nothing kept here: nothing sent");
        let other = crate::workers::Job { worker: WorkerId(10), ..kept(JobState::Unsent).expect("kept") };
        assert!(!starts(&m.update(restore(vec![(id, other)]))), "another worker's: not this task's");
        assert!(starts(&m.update(restore(vec![(id, kept(JobState::Unsent).expect("kept"))]))));
    }

    #[test]
    fn the_user_pairs_and_removes_and_the_worker_says_its_status() {
        let mut m = Model::default();
        assert!(m.update(Action::WorkerPaired { worker: atlas() }.sent_by(Origin::Socket)).is_empty());
        assert!(m.workers.is_empty(), "only the user pairs");
        let mut m = paired();
        let twin = Worker { id: WorkerId(10), name: "Atlas".into(), ..atlas() };
        m.update(Action::WorkerPaired { worker: twin }.sent_by(Origin::User));
        assert_eq!(m.workers.len(), 1, "one name, one worker: a tag names one");
        for name in ["2box", "Bryan's PC", ""] {
            m.update(
                Action::WorkerPaired { worker: Worker { id: WorkerId(11), name: name.into(), ..atlas() } }
                    .sent_by(Origin::User),
            );
        }
        assert_eq!(m.workers.len(), 1, "a name no `%` tag can name");
        let vitals =
            Vitals { cpu: 12, cores: Vec::new(), memory: 50, ram: None, disk: None, on_battery: true, jobs: 1, at: 5 };
        let said = |said| Action::WorkerSaid { worker: WorkerId(9), said };
        m.update(said(Said::Vitals(vitals.clone())).sent_by(Origin::Worker(WorkerId(9))));
        assert_eq!(m.workers[0].state(5), State::Busy);
        // A disk of no size is none said; more free than its size, its size.
        let disk = |m: &Model| m.workers[0].vitals.as_ref().and_then(|v| v.disk);
        for (said_disk, kept) in
            [(Some((0, 0)), None), (Some((u64::MAX, 7)), Some((7, 7))), (Some((3, 9)), Some((3, 9)))]
        {
            let vitals = Vitals { disk: said_disk, ..vitals.clone() };
            m.update(said(Said::Vitals(vitals.clone())).sent_by(Origin::Worker(WorkerId(9))));
            assert_eq!(disk(&m), kept, "{said_disk:?}");
        }
        m.update(Action::WorkerLost { worker: WorkerId(9), at: 100 }.sent_by(Origin::System));
        assert_eq!(m.workers[0].state(100), State::Reconnecting);
        let hello = Said::Hello {
            access: Default::default(),
            levels: true,
            raises: None,
            os: Os::Windows,
            arch: "aarch64".into(),
            runners: vec![RunnerId::Claude, RunnerId::Codex],
            aliases: Vec::new(),
            policy_rev: 2,
            offline_limit: 0,
            moves: true,
            gives: true,
            limits: false,
        };
        // Another worker's word for it is refused, whole.
        assert!(m.update(said(hello.clone()).sent_by(Origin::Worker(WorkerId(3)))).is_empty());
        assert_eq!(m.workers[0].link, Link::Lost { since: 100 });
        m.update(said(hello).sent_by(Origin::Worker(WorkerId(9))));
        assert_eq!((m.workers[0].link, m.workers[0].policy_rev, m.workers[0].arch.as_str()), (Link::Up, 2, "aarch64"));
        remove(&mut m, WorkerId(9));
        assert!(m.workers.is_empty());
    }

    fn peer() -> workers::Peer {
        workers::Peer {
            name: "atlas".into(),
            os: Os::Windows,
            arch: "x86_64".into(),
            policy: vec!["Folders: app".into()],
        }
    }

    /// A pairing whose worker allowed it, and the user in the list of `section`.
    fn allowed_from(section: Section) -> Model {
        let mut m = Model::default();
        let repo = |n| crate::repos::Repo {
            name: format!("r{n}"),
            path: format!("/code/r{n}"),
            branch: None,
            worktrees: vec![],
        };
        m.update(Action::SetRepos { repos: (0..3).map(repo).collect() }.sent_by(Origin::System));
        m.set_sidebar(Some(section));
        m.update(Action::MachinesPair);
        if m.list.is_none() {
            m.update(Action::FocusList);
        }
        for step in [PairStep::Waiting { closes: 120_000 }, PairStep::Compare { peer: peer() }] {
            m.update(Action::MachinesPairing { pair: step }.sent_by(Origin::System));
        }
        m.update(Action::MachinesPairing { pair: PairStep::Allowed }.sent_by(Origin::System));
        assert_eq!((m.sidebar(), m.mode()), (Some(section), Mode::List));
        assert!(matches!(m.pairing, Some(Pairing::Compare { allowed: true, .. })));
        m
    }

    /// A client puts Machines, which has no rows, in place of the list the user is in, whether that one has rows or
    /// none: ⌘↵ there pairs nothing, whatever they press first.
    #[test]
    fn a_machines_list_a_client_put_under_the_user_pairs_nothing() {
        let mut pairs = Vec::new();
        for (from, rows) in [(Section::Repos, true), (Section::Tasks, false)] {
            for moves in [false, true] {
                let mut m = allowed_from(from);
                assert_eq!(!m.list_rows().is_empty(), rows);
                m.update(Action::ToggleSection { section: Section::Machines }.sent_by(Origin::Socket));
                assert_eq!((m.sidebar(), m.mode()), (Some(Section::Machines), Mode::List));
                if moves {
                    m.update(Action::ListMove { delta: 1 });
                }
                pairs.extend(pairs_at(&mut m, 0).then_some((from, moves)));
            }
        }
        assert_eq!(pairs, []);
    }

    /// ⌘↵ pairs once Pair has been on show a moment from `now`, and not before.
    fn pairs_at(m: &mut Model, now: u64) -> bool {
        m.keys_seen(Some(now));
        let moment = crate::copy_ask::GUARD_MS;
        assert!(!m.pair_key(now + moment - 1), "before its moment");
        m.pair_key(now + moment)
    }

    /// The user's Machines, gone from under them and put back by a client: no more theirs, until they name it again.
    #[test]
    fn a_machines_list_a_client_takes_and_puts_back_pairs_nothing() {
        let toggle = |section| Action::ToggleSection { section };
        let mut m = allowed_from(Section::Machines);
        assert!(pairs_at(&mut m, 0));
        m.update(toggle(Section::Repos).sent_by(Origin::Socket));
        m.update(toggle(Section::Machines).sent_by(Origin::Socket));
        assert_eq!((m.sidebar(), m.mode()), (Some(Section::Machines), Mode::List));
        assert!(!pairs_at(&mut m, 1_000));
        m.update(toggle(Section::Repos));
        m.update(toggle(Section::Machines));
        assert!(pairs_at(&mut m, 2_000), "the user's own");
    }

    /// A row gone by nobody's step leaves the list the user's once they name a section. One a client opened stays its.
    #[test]
    fn machines_the_user_names_after_their_row_slid_pairs() {
        for by in [Origin::User, Origin::Socket] {
            let mut m = allowed_from(Section::Repos);
            m.update(Action::LeaveList);
            m.update(Action::FocusList.sent_by(by));
            let row = m.list_row();
            let left = m.repos.iter().skip(1).cloned().collect();
            m.update(Action::SetRepos { repos: left }.sent_by(Origin::System));
            assert!(row.is_some() && m.list_row() != row, "slid");
            m.update(Action::ToggleSection { section: Section::Machines });
            assert_eq!((m.sidebar(), m.mode()), (Some(Section::Machines), Mode::List));
            assert_eq!(pairs_at(&mut m, 0), by == Origin::User, "{by:?}");
        }
    }

    /// A client puts Machines in the user's list; the user's own key for it, under the key reference, does nothing.
    #[test]
    fn a_machines_key_that_does_nothing_makes_no_clients_list_pair() {
        let machines = || Action::ToggleSection { section: Section::Machines };
        let mut m = allowed_from(Section::Repos);
        m.update(machines().sent_by(Origin::Socket));
        for action in [Action::ToggleKeys, machines(), Action::ToggleKeys] {
            m.update(action);
        }
        assert_eq!((m.sidebar(), m.mode()), (Some(Section::Machines), Mode::List));
        assert!(!pairs_at(&mut m, 0));
    }

    /// The user is on the rail as a client opens the list: that list is the client's, whatever they name in it.
    #[test]
    fn a_list_a_client_opens_from_the_users_rail_pairs_nothing() {
        let mut m = allowed_from(Section::Repos);
        m.update(Action::LeaveList);
        m.set_sidebar(None);
        m.rail_focus = Some(crate::model::zones::RailFocus::Left(Section::Repos));
        assert_eq!((m.mode(), m.list), (Mode::List, None));
        m.update(Action::FocusList.sent_by(Origin::Socket));
        assert!(m.list.is_some());
        if m.sidebar() != Some(Section::Machines) {
            m.update(Action::ToggleSection { section: Section::Machines });
        }
        assert_eq!((m.sidebar(), m.mode()), (Some(Section::Machines), Mode::List));
        assert!(!pairs_at(&mut m, 0));
    }

    /// What the user opens over the digits takes ⌘↵, and their moment starts again as it closes.
    #[test]
    fn what_covers_the_digits_keeps_pair_from_the_keys() {
        let mut m = allowed_from(Section::Machines);
        assert!(pairs_at(&mut m, 0));
        for (open, close) in [(Action::FocusEditOpen, Action::FocusEditClose), (Action::ToggleKeys, Action::ToggleKeys)]
        {
            m.update(open.clone());
            assert!((m.focus_edit.is_some() || m.keys) && m.mode() == Mode::List, "{open:?}");
            assert!(!pairs_at(&mut m, 1_000), "{open:?}");
            m.update(close);
            assert!(!m.pair_key(u64::MAX) && pairs_at(&mut m, 9_000), "{open:?}");
        }
        // A pane's agent menu (⌘⌃V), and Ask's card with a proposal: theirs are Esc, ↵ and ⌘↵.
        m.agent.menu = Some(crate::agent_mode::Menu { pane: 1, selected: Some(0) });
        assert!(m.mode() == Mode::List && !m.pairing_keys() && !pairs_at(&mut m, 1_000), "the agent menu");
        m.agent.menu = None;
        let proposal = Some(crate::model::remote_say::Decision::Idea { text: "a city".into() });
        m.ask_bar = Some(crate::model::ask_bar::AskBar { proposal, ..Default::default() });
        assert!(m.ask_keys().escape && m.mode() == Mode::List, "{:?}", m.ask_bar);
        assert!(!m.pairing_keys() && !pairs_at(&mut m, 1_000), "Ask's card");
        assert!(m.pairing_types(), "a code's letters are still typed under it");
        m.ask_bar = None;
        // The Curtain too.
        m.update(Action::CurtainDraw { now: 1_000, seed: 7 });
        assert!(m.curtain.is_some() && !pairs_at(&mut m, 1_000));
        m.curtain = None;
        assert!(!m.pair_key(u64::MAX) && pairs_at(&mut m, 9_000));
    }

    /// The moment before ⌘↵ pairs is one the digits were on show: another list had it until now.
    #[test]
    fn the_moment_before_pair_starts_as_machines_comes_on_show() {
        let mut m = allowed_from(Section::Repos);
        for at in [9_000, 20_000] {
            m.keys_seen(Some(at - 5_000));
            m.update(Action::ToggleSection { section: Section::Machines });
            assert_eq!((m.sidebar(), m.mode()), (Some(Section::Machines), Mode::List));
            assert!(pairs_at(&mut m, at));
            // Machines still beside a pane the user went to: no digits there, until they are back in the list.
            m.update(Action::LeaveList);
            m.set_sidebar(Some(Section::Machines));
            m.keys_seen(Some(at + 1_000));
            assert_eq!((m.sidebar(), m.list), (Some(Section::Machines), None));
            m.update(Action::FocusList);
            assert!(pairs_at(&mut m, at + 5_000));
            m.update(Action::ToggleSection { section: Section::Repos });
        }
    }

    /// Code, waiting, the digits, the worker's Allow, the user's Pair, both pins: in that order
    /// only, each control the user's, each step the shell's.
    #[test]
    fn a_pairing_goes_code_digits_allow_pair_in_order() {
        let mut m = Model::default();
        let step = |m: &mut Model, step| m.update(Action::MachinesPairing { pair: step }.sent_by(Origin::System));
        assert!(m.update(Action::MachinesPair.sent_by(Origin::Socket)).is_empty());
        assert_eq!(m.pairing, None, "only the user pairs");
        m.set_sidebar(Some(Section::Machines));
        m.update(Action::MachinesPair.sent_by(Origin::User));
        step(&mut m, PairStep::Mistyped { why: "a typo".into() });
        assert_eq!(m.pairing, Some(Pairing::Code { error: Some("a typo".into()) }));
        // No digits before the window is open, and no Pair before the worker's Allow.
        step(&mut m, PairStep::Compare { peer: peer() });
        assert!(matches!(m.pairing, Some(Pairing::Code { .. })));
        step(&mut m, PairStep::Waiting { closes: 120_000 });
        step(&mut m, PairStep::Compare { peer: peer() });
        assert!(m.update(Action::MachinesPairConfirm.sent_by(Origin::User)).is_empty(), "not yet allowed");
        assert!(!pairs_at(&mut m, 0), "not yet allowed");
        step(&mut m, PairStep::Allowed);
        // ⌘↵ pairs once it has been on show a moment, in the list the user opened: not in one a client did.
        assert!(pairs_at(&mut m, 7_000));
        m.update(Action::FocusList);
        assert!(!pairs_at(&mut m, 8_000), "the keyboard is in a pane");
        // The same list, opened by a client, then by the user.
        for by in [Origin::Socket, Origin::User] {
            m.set_sidebar(Some(Section::Machines));
            m.update(Action::FocusList.sent_by(by));
            assert_eq!((m.sidebar(), m.mode()), (Some(Section::Machines), Mode::List));
            assert_eq!(pairs_at(&mut m, 9_000), by == Origin::User, "{by:?}");
            m.update(Action::LeaveList);
        }
        assert!(m.update(Action::MachinesPairConfirm.sent_by(Origin::Socket)).is_empty());
        let effects = m.update(Action::MachinesPairConfirm.sent_by(Origin::User));
        assert_eq!(effects, [Effect::WorkerPairConfirm]);
        // The worker joins only from the shell, only once confirmed.
        assert!(
            m.update(Action::MachinesPairing { pair: PairStep::Paired { worker: atlas() } }.sent_by(Origin::User))
                .is_empty()
        );
        step(&mut m, PairStep::Paired { worker: atlas() });
        assert_eq!((m.pairing.clone(), m.workers.len()), (None, 1));
        step(&mut m, PairStep::Paired { worker: Worker { id: WorkerId(2), name: "b".into(), ..atlas() } });
        assert_eq!(m.workers.len(), 1, "no pairing under way: nothing joins");
    }

    #[test]
    fn cancel_a_new_pairing_or_the_flag_off_ends_the_one_under_way() {
        let mut m = Model::default();
        let step = |m: &mut Model, step| m.update(Action::MachinesPairing { pair: step }.sent_by(Origin::System));
        m.update(Action::MachinesPair.sent_by(Origin::User));
        assert!(
            m.update(Action::MachinesPairCancel.sent_by(Origin::User)).is_empty(),
            "no window yet: nothing to burn"
        );
        m.update(Action::MachinesPair.sent_by(Origin::User));
        step(&mut m, PairStep::Waiting { closes: 1 });
        assert_eq!(m.update(Action::MachinesPair.sent_by(Origin::User)), [Effect::WorkerPairCancel]);
        assert_eq!(m.pairing, Some(Pairing::Code { error: None }));
        step(&mut m, PairStep::Waiting { closes: 1 });
        step(&mut m, PairStep::Failed { why: "the code ran out".into() });
        assert_eq!(m.pairing, Some(Pairing::Failed { why: "the code ran out".into() }));
        m.update(Action::MachinesPair.sent_by(Origin::User));
        step(&mut m, PairStep::Waiting { closes: 1 });
        let off = Features::all().with(Feature::Workers, false);
        assert_eq!(m.update(Action::SetFeatures { features: off }.sent_by(Origin::System)), [Effect::WorkerPairCancel]);
        assert_eq!(m.pairing, None);
    }

    #[test]
    fn removing_a_worker_forgets_its_pin_and_restore_keeps_tags_apart() {
        let mut m = paired();
        assert_eq!(remove(&mut m, WorkerId(9)), [Effect::WorkerForget(WorkerId(9))]);
        assert!(remove(&mut m, WorkerId(9)).is_empty());
        let twin = Worker { id: WorkerId(10), name: "ATLAS".into(), ..atlas() };
        assert!(
            m.update(Action::WorkersRestore { workers: vec![atlas()], jobs: Vec::new() }.sent_by(Origin::User))
                .is_empty()
        );
        m.update(Action::WorkersRestore { workers: vec![atlas(), twin], jobs: Vec::new() }.sent_by(Origin::System));
        assert_eq!(m.workers, [atlas()]);
    }

    #[test]
    fn a_workers_row_opens_by_the_users_click_and_closes_with_its_worker_gone() {
        let mut m = paired();
        let open = Action::MachineOpen { worker: WorkerId(9) };
        m.update(open.clone().sent_by(Origin::Socket));
        assert!(m.machines_open.is_empty(), "only the user opens a row");
        m.update(Action::MachineOpen { worker: WorkerId(3) }.sent_by(Origin::User));
        assert!(m.machines_open.is_empty(), "no row for a worker not paired");
        m.update(open.clone().sent_by(Origin::User));
        assert_eq!(m.machines_open, [WorkerId(9)]);
        m.update(open.clone().sent_by(Origin::User));
        assert!(m.machines_open.is_empty(), "again: closed");
        m.update(open.sent_by(Origin::User));
        m.update(Action::WorkersRestore { workers: vec![atlas()], jobs: Vec::new() }.sent_by(Origin::System));
        assert_eq!(m.machines_open, [WorkerId(9)], "a restore keeps a row its worker still has");
        // Re-paired under a name another worker has: refused, and its row goes with it.
        let mini = Worker { id: WorkerId(10), name: "mini".into(), ..atlas() };
        m.update(Action::WorkersRestore { workers: vec![atlas(), mini], jobs: Vec::new() }.sent_by(Origin::System));
        m.pairing = Some(Pairing::Confirmed { peer: peer() });
        let renamed = Worker { name: "mini".into(), ..atlas() };
        m.update(Action::MachinesPairing { pair: PairStep::Paired { worker: renamed } }.sent_by(Origin::System));
        assert!(m.machines_open.is_empty(), "{:?}", m.workers);
        m.update(Action::WorkersRestore { workers: vec![atlas()], jobs: Vec::new() }.sent_by(Origin::System));
        m.update(Action::MachineOpen { worker: WorkerId(9) }.sent_by(Origin::User));
        remove(&mut m, WorkerId(9));
        assert!(m.machines_open.is_empty());
    }

    /// Listed, confirmed and set up on the user's word alone, one that can be; its worker joins from
    /// the shell, and set up again takes its old row.
    #[test]
    fn a_providers_machine_is_set_up_on_the_users_word_and_joins_the_workers() {
        use crate::hosts::Host;
        let at = |id: &str| HostId { provider: "lab".into(), id: id.into() };
        let host = |id: &str, ready| Host { id: at(id), name: id.into(), os: Os::Linux, ready, status: "x".into() };
        let mut m = Model::default();
        show_machines(&mut m);
        let user = |m: &mut Model, a: Action| m.update(a.sent_by(Origin::User));
        let shell = |m: &mut Model, a: Action| m.update(a.sent_by(Origin::System));
        let connect = |id: &str| Action::HostDo { ask: HostAsk::Connect(at(id)) };
        let ask = |id: &str| Action::HostAsk { ask: Some(HostAsk::Connect(at(id))) };
        let read = || Action::HostsRead { provider: "lab".into() };
        assert!(user(&mut m, read()).is_empty(), "no such provider in the settings");
        let lab = r#"{"workers": {"providers": {"lab":
            {"list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"]}}}}"#;
        m.update(Action::SettingsRead { text: lab.into(), written: false });
        let by = Box::new(m.workers_reach.providers["lab"].clone());
        assert!(m.update(read().sent_by(Origin::Socket)).is_empty(), "never an agent's");
        assert_eq!(user(&mut m, read()), [Effect::HostsRead { provider: "lab".into(), by: by.clone() }]);
        assert!(user(&mut m, read()).is_empty(), "one listing at a time");
        let said = |by: &crate::settings::Provider, ids: &[&str]| Action::HostsSaid {
            provider: "lab".into(),
            by: by.clone().into(),
            result: Ok(ids.iter().map(|id| host(id, *id == "up")).collect()),
        };
        // The settings changed as it was asked: the old commands' answer is not the new ones'.
        shell(&mut m, said(&crate::settings::Provider { ready: "x".into(), ..(*by).clone() }, &["old"]));
        assert!(m.hosts.of["lab"].reading && m.hosts.of["lab"].list.is_none());
        shell(&mut m, said(&by, &["up", "down"]));
        assert!(user(&mut m, connect("up")).is_empty(), "not before its confirm shows");
        user(&mut m, ask("down"));
        assert_eq!(m.hosts.asked, None, "not running");
        user(&mut m, ask("up"));
        assert!(m.update(connect("up").sent_by(Origin::Socket)).is_empty());
        assert_eq!(user(&mut m, connect("up")), [Effect::HostConnect { host: host("up", true) }]);
        let worker = Worker { host: Some(at("up")), ..atlas() };
        let step = |id: &str, step| Action::HostStepped { host: at(id), step };
        shell(&mut m, step("down", Step::Joined { worker: worker.clone() }));
        assert!(m.workers.is_empty(), "not the one under way");
        shell(&mut m, step("up", Step::At(Stage::Pairing)));
        assert_eq!(m.hosts.connecting, Some((at("up"), Stage::Pairing)));
        shell(&mut m, step("up", Step::Joined { worker: worker.clone() }));
        assert_eq!((m.workers.len(), m.hosts.connecting.clone()), (1, None));
        // Busy: setting it up again would end its task.
        let busy =
            Vitals { cpu: 1, cores: Vec::new(), memory: 1, ram: None, disk: None, on_battery: false, jobs: 1, at: 0 };
        m.workers[0].vitals = Some(busy);
        user(&mut m, ask("up"));
        assert_eq!(m.hosts.asked, None);
        m.workers[0].vitals = None;
        user(&mut m, ask("up"));
        user(&mut m, connect("up"));
        shell(&mut m, step("up", Step::Failed { why: "no".into() }));
        assert_eq!((m.hosts.failed.clone(), m.workers.len()), (Some((at("up"), "Not connected: no".into())), 1));
        user(&mut m, ask("up"));
        user(&mut m, connect("up"));
        shell(&mut m, step("up", Step::Joined { worker: worker.clone() }));
        assert_eq!((m.workers.len(), m.hosts.failed.clone()), (1, None));
        // Removed while it is set up again: gone for good.
        user(&mut m, ask("up"));
        user(&mut m, connect("up"));
        remove(&mut m, worker.id);
        assert_eq!(m.hosts.connecting, None);
        shell(&mut m, step("up", Step::Joined { worker: worker.clone() }));
        assert!(m.workers.is_empty());
        user(&mut m, ask("up"));
        user(&mut m, connect("up"));
        shell(&mut m, step("up", Step::Joined { worker: worker.clone() }));
        // Its key lost there: the worker it was is removed, its pin forgotten.
        user(&mut m, ask("up"));
        user(&mut m, connect("up"));
        let anew = Worker { id: WorkerId(77), ..worker.clone() };
        let effects = shell(&mut m, step("up", Step::Joined { worker: anew }));
        assert!(effects.contains(&Effect::WorkerForget(worker.id)), "{effects:?}");
        assert_eq!(m.workers.iter().map(|w| w.id).collect::<Vec<_>>(), [WorkerId(77)]);
        // Its way in changed as it is set up: what comes of that is no machine of the new one's.
        user(&mut m, ask("up"));
        user(&mut m, connect("up"));
        m.update(Action::SettingsRead { text: lab.replace("\"ssh\", ", "\"other\", "), written: false });
        let none = crate::hosts::Hosts { sign_asks: m.hosts.sign_asks, ..Default::default() };
        assert_eq!(m.hosts, none);
        let off = Features::all().with(Feature::Workers, false);
        shell(&mut m, Action::SetFeatures { features: off });
        let none = crate::hosts::Hosts { sign_asks: m.hosts.sign_asks, ..Default::default() };
        assert_eq!(m.hosts, none);
    }

    /// A machine made, then deleted with its worker: each on the user's yes to its confirm, never as a
    /// task runs there, and only by a provider that can.
    #[test]
    fn a_providers_machine_is_made_and_deleted_on_the_users_yes() {
        use crate::hosts::Host;
        let mut m = Model::default();
        show_machines(&mut m);
        let user = |m: &mut Model, a: Action| m.update(a.sent_by(Origin::User));
        let shell = |m: &mut Model, a: Action| m.update(a.sent_by(Origin::System));
        let id = HostId { provider: "lab".into(), id: "up".into() };
        let (create, delete) = (HostAsk::Create("lab".into()), HostAsk::Delete(id.clone()));
        let ask = |ask: &HostAsk| Action::HostAsk { ask: Some(ask.clone()) };
        let yes = |ask: &HostAsk| Action::HostDo { ask: ask.clone() };
        let settings = |more: &str| {
            let ssh = r#""ssh": ["ssh", "{options}", "{id}", "{command}"]"#;
            let text = format!(r#"{{"workers": {{"providers": {{"lab": {{"list": ["vms"], {ssh}{more}}}}}}}}}"#);
            Action::SettingsRead { text, written: false }
        };
        let list = |m: &mut Model| {
            user(m, Action::HostsRead { provider: "lab".into() });
            let by = Box::new(m.workers_reach.providers["lab"].clone());
            let host = Host { id: id.clone(), name: "up".into(), os: Os::Linux, ready: true, status: "x".into() };
            shell(m, Action::HostsSaid { provider: "lab".into(), by, result: Ok(vec![host]) });
        };
        m.update(settings(""));
        list(&mut m);
        for act in [&create, &delete] {
            user(&mut m, ask(act));
            assert_eq!(m.hosts.asked, None, "it says no way to");
        }
        m.update(settings(r#", "create": ["vms", "new"], "delete": ["vms", "rm", "{id}"]"#));
        list(&mut m);
        let by = Box::new(m.workers_reach.providers["lab"].clone());
        let done = |ask: &HostAsk, result| Action::HostDone { ask: ask.clone(), result };
        let here = Host { id: id.clone(), name: "up".into(), os: Os::Linux, ready: true, status: "x".into() };
        let said =
            |list: &[Host]| Action::HostsSaid { provider: "lab".into(), by: by.clone(), result: Ok(list.to_vec()) };
        assert!(user(&mut m, yes(&create)).is_empty(), "not before its confirm shows");
        user(&mut m, ask(&delete));
        assert!(user(&mut m, yes(&create)).is_empty(), "another's confirm");
        user(&mut m, ask(&create));
        assert!(m.update(yes(&create).sent_by(Origin::Socket)).is_empty(), "never an agent's");
        assert_eq!(user(&mut m, yes(&create)), [Effect::HostCreate { provider: "lab".into(), by: by.clone() }]);
        user(&mut m, ask(&create));
        assert_eq!(m.hosts.asked, None, "one at a time");
        // Made or not, the list is read again.
        let read = [Effect::HostsRead { provider: "lab".into(), by: by.clone() }];
        assert_eq!(shell(&mut m, done(&create, Err("no quota".into()))), read);
        shell(&mut m, said(&[here.clone()]));
        assert_eq!(m.hosts.unmade["lab"], "no quota", "said once the list is read too");
        assert!(shell(&mut m, done(&create, Ok(()))).is_empty(), "none is being made");
        // A list asked for before the making ended is of before it: read once more.
        user(&mut m, ask(&create));
        user(&mut m, yes(&create));
        user(&mut m, Action::HostsRead { provider: "lab".into() });
        assert!(shell(&mut m, done(&create, Ok(()))).is_empty(), "one read at a time");
        assert_eq!(shell(&mut m, said(&[])), read);
        assert_eq!(m.hosts.all().count(), 1, "the older list is not taken");
        shell(&mut m, said(&[here.clone()]));
        // Its worker in use, it stays: by its last word, the link up or lost until the lease ends; by a job
        // sent; under another provider's name.
        let busy =
            Vitals { cpu: 1, cores: Vec::new(), memory: 1, ram: None, disk: None, on_battery: false, jobs: 1, at: 0 };
        m.workers.push(Worker { host: Some(id.clone()), vitals: Some(busy), offline_limit: 50, ..atlas() });
        m.now = 100;
        let may = |m: &Model| m.host_may(&delete);
        assert!(!may(&m), "a task runs there");
        m.workers[0].link = Link::Lost { since: 60 };
        assert!(!may(&m), "it runs on for its lease");
        m.workers[0].host = Some(HostId { provider: "other".into(), ..id.clone() });
        assert!(!may(&m), "the same machine");
        m.workers[0].host = Some(id.clone());
        m.now = 110;
        assert!(may(&m), "its lease ended them");
        (m.workers[0].vitals, m.workers[0].link) = (None, Link::Up);
        let task = on_atlas(&mut m, workers::JobState::Sent);
        assert!(!may(&m), "sent, not in its vitals yet");
        m.agents.clear();
        m.workers[0].link = Link::Lost { since: 0 };
        assert!(may(&m), "its lease ended it");
        m.tasks.list.iter_mut().filter_map(|t| t.job.as_mut()).for_each(|j| j.stage = workers::JobState::Unsent);
        assert!(!may(&m), "it goes out once the link is back");
        m.tasks.members = std::mem::take(&mut m.tasks.list);
        assert!(!may(&m), "a call's member there too");
        m.tasks.list = std::mem::take(&mut m.tasks.members);
        m.workers[0].link = Link::Up;
        m.tasks.set_job(task, None);
        m.agents.clear();
        user(&mut m, ask(&delete));
        assert_eq!(user(&mut m, yes(&delete)), [Effect::HostDelete { host: id.clone(), by: by.clone() }]);
        // As it goes: not set up, given no task, and the settings changed do not end it.
        user(&mut m, ask(&HostAsk::Connect(id.clone())));
        assert_eq!(m.hosts.asked, None);
        let worker = m.workers[0].clone();
        assert_eq!(m.worker_takes(&worker, Some("web"), None), Err("atlas is being deleted".into()));
        assert_eq!(m.machine_for(&m.draft("fix it %atlas >web")).machine, None);
        assert_eq!(m.agent_start(&Subject::Task(task)), None);
        let renamed = r#", "name": "Lab", "create": ["vms", "new"], "delete": ["vms", "rm", "{id}"]"#;
        m.update(settings(renamed));
        assert_eq!(m.hosts.deleting, Some(id.clone()));
        m.update(settings(r#", "create": ["vms", "new"], "delete": ["vms", "rm", "{id}"]"#));
        list(&mut m);
        // Failed, or still listed: its worker stays.
        for (result, why) in [(Err("no".into()), "Not deleted: no"), (Ok(()), "still listed")] {
            m.hosts.deleting = Some(id.clone());
            assert_eq!(shell(&mut m, done(&delete, result)), read);
            shell(&mut m, said(&[here.clone()]));
            assert_eq!((m.workers.len(), m.hosts.deleting.clone()), (1, None));
            assert!(m.hosts.failed.as_ref().is_some_and(|(_, said)| said.contains(why)), "{:?}", m.hosts.failed);
        }
        user(&mut m, ask(&delete));
        user(&mut m, yes(&delete));
        let gone = m.workers[0].id;
        assert_eq!(shell(&mut m, done(&delete, Ok(()))), read);
        assert_eq!(shell(&mut m, said(&[])), [Effect::WorkerForget(gone)]);
        assert_eq!((m.workers.len(), m.hosts.all().count(), m.hosts.deleting.clone()), (0, 0, None));
    }

    /// A machine set up is asked whether Claude is signed in there; the user's Sign in opens one terminal
    /// at it, and its close asks again.
    #[test]
    fn a_machine_set_up_is_signed_in_through_a_terminal() {
        use crate::hosts::{Host, SignedIn};
        let mut m = Model::default();
        let ssh = r#"{"workers": {"providers": {"lab": {"list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"]}}}}"#;
        m.update(Action::SettingsRead { text: ssh.into(), written: false });
        let user = |m: &mut Model, a: Action| m.update(a.sent_by(Origin::User));
        let shell = |m: &mut Model, a: Action| m.update(a.sent_by(Origin::System));
        let id = HostId { provider: "lab".into(), id: "up".into() };
        let by = Box::new(m.workers_reach.providers["lab"].clone());
        let host = Host { id: id.clone(), name: "up".into(), os: Os::Linux, ready: true, status: "x".into() };
        let read = Action::HostsRead { provider: "lab".into() };
        let said = Action::HostsSaid { provider: "lab".into(), by, result: Ok(vec![host]) };
        let sign = Action::HostSignIn { host: id.clone(), login: Login::Runner(RunnerId::Claude) };
        let check = |ask| [Effect::HostSignCheck { host: id.clone(), ask }];
        let claude = |yes: Option<bool>| yes.into_iter().map(|yes| (RunnerId::Claude, Some(yes))).collect();
        let answer =
            |ask, yes| Action::HostSigned { host: id.clone(), ask, runners: claude(yes), github: Some(Gh::Out) };
        user(&mut m, read.clone());
        assert!(shell(&mut m, said.clone()).is_empty() && user(&mut m, sign.clone()).is_empty(), "not set up");
        m.workers.push(Worker { host: Some(id.clone()), ..atlas() });
        user(&mut m, read);
        assert_eq!(shell(&mut m, said), check(1), "asked at each list");
        shell(&mut m, answer(1, Some(false)));
        let yes = |m: &Model| m.hosts.signed.get(&id).and_then(|s| s.runners.get(&RunnerId::Claude).copied());
        assert_eq!(
            (yes(&m), m.host_logins(&id)),
            (Some(false), vec![Login::Runner(RunnerId::Claude)]),
            "GitHub's waits"
        );
        assert!(m.update(sign.clone().sent_by(Origin::Socket)).is_empty(), "only the user's");
        let opened = user(&mut m, sign.clone());
        let pane = m.hosts.signing.clone().unwrap().pane;
        assert!(opened.contains(&Effect::Opened(pane)));
        assert!(
            opened.contains(&Effect::HostSignIn { pane, host: id.clone(), login: Login::Runner(RunnerId::Claude) }),
            "{opened:?}"
        );
        user(&mut m, sign);
        assert_eq!(m.panes.iter().filter(|p| p.kind == crate::model::Kind::Terminal).count(), 1, "one terminal");
        // Its text (a link, a code) is in no file, nor its tab.
        let history = crate::workbook::History { lines: vec!["s3cret".into()], ..Default::default() };
        let file = m.layout_file(&[], &[(pane, history)], 100);
        assert!(!format!("{file:?}").contains("s3cret") && !format!("{file:?}").contains("Sign in to Claude"));
        assert!(shell(&mut m, Action::Close { pane: Some(pane) }).contains(&check(2)[0]));
        assert_eq!(m.hosts.signing, None);
        assert!(matches!(shell(&mut m, answer(2, Some(true)))[..], [Effect::Told { .. }]));
        assert!(shell(&mut m, answer(2, Some(true))).is_empty(), "said once");
        shell(&mut m, answer(1, Some(false)));
        shell(&mut m, answer(2, None));
        assert_eq!(yes(&m), Some(true), "not an older ask's answer, nor none");
        // Then its gh, the same way.
        assert_eq!(m.host_logins(&id), [Login::GitHub]);
        let opened = user(&mut m, Action::HostSignIn { host: id.clone(), login: Login::GitHub });
        let pane = m.hosts.signing.clone().unwrap().pane;
        assert!(opened.contains(&Effect::HostSignIn { pane, host: id.clone(), login: Login::GitHub }), "{opened:?}");
        assert_eq!(m.host_logins(&id), [], "one terminal");
        let anyone = crate::tasks::Caller::Anyone;
        assert!(m.pane_types(pane, anyone).is_err() && m.pane_reads(pane, anyone).is_err(), "no client's");
        let tab = m.tab_panes().iter().position(|panes| panes.contains(&pane));
        for takes in [
            Action::Close { pane: Some(pane) },
            Action::Close { pane: None },
            Action::CloseTab { index: tab },
            Action::MovePane { pane: Some(pane), tab: 0 },
        ] {
            assert!(m.update(takes.sent_by(Origin::Socket)).is_empty(), "the user is in it");
            assert!(m.pane(pane).is_some() && m.hosts.signing.is_some());
        }
        // Its code: copied, and GitHub's page opened, once; from its own terminal alone.
        let says = |pane, code: &str| Action::HostSignCode { pane, code: Some(code.into()) };
        assert!(m.update(says(pane, "1A2B-3C4D").sent_by(Origin::Socket)).is_empty(), "never a client's");
        assert!(
            shell(&mut m, says(pane + 1, "1A2B-3C4D")).is_empty() && shell(&mut m, says(pane, "rm -rf")).is_empty()
        );
        let page = Effect::OpenWeb { url: "https://github.com/login/device".into() };
        let told = shell(&mut m, says(pane, "1A2B-3C4D"));
        assert_eq!(told[..2], [Effect::CopyText { text: "1A2B-3C4D".into() }, page.clone()]);
        assert!(shell(&mut m, says(pane, "9Z9Z-9Z9Z")).is_empty(), "once");
        // Again by the user's buttons, no client's.
        let help = |copy| Action::HostSignHelp { copy };
        assert!(m.update(help(true).sent_by(Origin::Socket)).is_empty());
        assert_eq!(user(&mut m, help(true))[0], Effect::CopyText { text: "1A2B-3C4D".into() });
        assert_eq!(user(&mut m, help(false)), [page]);
        // Failed there: the code is no good, and no line after it gives one.
        shell(&mut m, Action::HostSignCode { pane, code: None });
        assert!(m.hosts.signing.as_ref().is_some_and(|s| s.failed && s.code.is_none()));
        assert!(user(&mut m, help(true)).is_empty() && shell(&mut m, says(pane, "9Z9Z-9Z9Z")).is_empty());
        shell(&mut m, Action::Close { pane: Some(pane) });
        let github = |github| Action::HostSigned { host: id.clone(), ask: 3, runners: claude(Some(true)), github };
        assert!(shell(&mut m, github(None)).is_empty());
        assert_eq!(m.host_logins(&id), [Login::GitHub], "not asked: still offered");
        assert!(shell(&mut m, github(Some(Gh::Absent))).is_empty());
        assert_eq!(m.host_logins(&id), [], "no gh to sign in");
        shell(&mut m, github(Some(Gh::Out)));
        assert!(matches!(shell(&mut m, github(Some(Gh::In)))[..], [Effect::Told { .. }]));
        assert_eq!(m.host_logins(&id), []);
        // A worker too old to say of Claude.
        m.hosts.signed.insert(id.clone(), SignedIn { ask: 3, runners: Default::default(), github: Some(Gh::Out) });
        assert_eq!(m.host_logins(&id), [], "Claude's first");
        m.update(Action::SettingsRead { text: ssh.replace("\"ssh\", \"{o", "\"other\", \"{o"), written: false });
        shell(&mut m, answer(3, Some(false)));
        assert_eq!(yes(&m), None, "another machine's now");
    }

    #[test]
    fn a_repository_is_cloned_on_a_machine_set_up_on_the_users_word() {
        let mut m = Model::default();
        let lab = r#"{"workers": {"providers": {"lab": {"list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"], "delete": ["vms", "{id}"]}}}}"#;
        m.update(Action::SettingsRead { text: lab.into(), written: false });
        let user = |m: &mut Model, a: Action| m.update(a.sent_by(Origin::User));
        let shell = |m: &mut Model, a: Action| m.update(a.sent_by(Origin::System));
        let id = HostId { provider: "lab".into(), id: "up".into() };
        let by = Box::new(m.workers_reach.providers["lab"].clone());
        let host =
            crate::hosts::Host { id: id.clone(), name: "up".into(), os: Os::Linux, ready: true, status: "x".into() };
        user(&mut m, Action::HostsRead { provider: "lab".into() });
        shell(&mut m, Action::HostsSaid { provider: "lab".into(), by, result: Ok(vec![host]) });
        let open = Action::HostClone { host: id.clone() };
        user(&mut m, open.clone());
        assert_eq!(m.clone, None, "not set up");
        m.workers.push(Worker { host: Some(id.clone()), ..atlas() });
        m.update(open.clone().sent_by(Origin::Socket));
        assert_eq!(m.clone, None, "only the user's");
        user(&mut m, open.clone());
        assert_eq!(m.clone.as_ref().and_then(|d| d.on.as_ref()), Some(&id));
        m.clone.as_mut().unwrap().query = crate::edit::Field::new("octo/hello", 100);
        assert_eq!(m.clone_destination(), None, "no folder of this Mac's");
        let remote = crate::clone::Remote::new("octo", "hello").unwrap();
        let choose = Action::CloneChoose { index: None };
        assert_eq!(user(&mut m, choose), [Effect::HostClone { host: id.clone(), remote: remote.clone() }]);
        assert!(m.clone.is_none() && m.cloning.is_none() && m.hosts.cloning == Some(id.clone()), "its row shows it");
        assert_eq!(m.sidebar(), Some(crate::model::Section::Machines));
        // What its worker says, cleaned; another clone's late line is not this one's.
        let says = |m: &mut Model, name: &str, line: &str| {
            let remote = crate::clone::Remote::new("octo", name).unwrap();
            shell(m, Action::HostCloneSaid { host: id.clone(), remote, line: line.into() });
            (m.hosts.clone_said.command.clone(), m.hosts.clone_said.line.clone())
        };
        let ran = "gh repo clone octo/hello".to_string();
        assert_eq!(says(&mut m, "hello", "ran: gh repo clone octo/hello"), (ran.clone(), String::new()));
        let at = (ran, "Receiving objects:  45%".to_string());
        assert_eq!(says(&mut m, "hello", "at: \u{1b}[1mReceiving objects:  45%"), at);
        assert_eq!(says(&mut m, "other", "at: late"), at);
        assert_eq!(says(&mut m, "hello", "cloned"), at);
        // The one on its way is not taken off, one waiting is, by the user alone.
        let other = crate::clone::Remote::new("octo", "other").unwrap();
        m.hosts.clones.push(other.clone());
        let off = |remote: &crate::clone::Remote| Action::HostUnclone { host: id.clone(), remote: remote.clone() };
        user(&mut m, off(&remote));
        m.update(off(&other).sent_by(Origin::Socket));
        assert_eq!(m.hosts.clones, [remote.clone(), other.clone()]);
        user(&mut m, off(&other));
        assert_eq!(m.hosts.clones, [remote]);
        let may = |m: &Model, ask| m.host_may(&ask);
        assert!(!may(&m, HostAsk::Delete(id.clone())) && !may(&m, HostAsk::Connect(id.clone())), "it would end it");
        m.hosts.cloning = Some(HostId { provider: "another".into(), ..id.clone() });
        assert!(!may(&m, HostAsk::Connect(id.clone())), "the same machine, by another provider");
        user(&mut m, open.clone());
        assert_eq!(m.clone, None, "another machine's clone is on its way");
        m.hosts.cloning = Some(id.clone());
        let done = |result| Action::HostCloned { host: id.clone(), result };
        assert!(matches!(shell(&mut m, done(Err("no gh".into())))[..], [Effect::Failed { .. }]));
        assert_eq!(m.hosts.unclonable, Some((id.clone(), "hello not cloned: no gh".into())));
        assert!(shell(&mut m, done(Ok(()))).is_empty(), "ended once");
        assert!(may(&m, HostAsk::Delete(id.clone())) && m.host_clones(&id));
        // The feature off and on: the command is said once, so it is kept with its clone.
        m.hosts.cloning = Some(id.clone());
        m.hosts.clone_said.command = "gh".into();
        for on in [false, true] {
            shell(&mut m, Action::SetFeatures { features: Features::all().with(Feature::Workers, on) });
        }
        assert_eq!((&m.hosts.cloning, m.hosts.clone_said.command.as_str()), (&Some(id), "gh"));
    }

    /// Codex signed out there: its own sign-in beside the others, and no task of its starts there until then.
    #[test]
    fn a_machine_offers_codex_its_own_sign_in() {
        let mut m = Model::default();
        let lab = r#"{"workers": {"providers": {"lab": {"list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"]}}}}"#;
        m.update(Action::SettingsRead { text: lab.into(), written: false });
        let id = HostId { provider: "lab".into(), id: "up".into() };
        let runners = vec![RunnerId::Claude, RunnerId::Codex];
        m.workers.push(Worker { host: Some(id.clone()), runners, ..atlas() });
        let codex = Login::Runner(RunnerId::Codex);
        let answer = |m: &mut Model, claude, codex| {
            let ask = m.hosts.sign_asks;
            m.hosts.signed.entry(id.clone()).or_default().ask = ask;
            let runners = [(RunnerId::Claude, Some(claude)), (RunnerId::Codex, codex)].into();
            let said = Action::HostSigned { host: id.clone(), ask, runners, github: Some(Gh::Out) };
            m.update(said.sent_by(Origin::System))
        };
        let takes = |m: &Model, agent| m.worker_takes(&m.workers[0], Some("app"), Some(agent));
        assert_eq!(takes(&m, "codex"), Ok(()), "not asked yet: let try");
        answer(&mut m, false, Some(false));
        assert_eq!(m.host_logins(&id), [Login::Runner(RunnerId::Claude), codex]);
        assert_eq!(takes(&m, "claude"), Ok(()), "its lent sign-in may be back unseen");
        answer(&mut m, true, Some(false));
        assert_eq!(m.host_logins(&id), [codex, Login::GitHub]);
        let why = "atlas is not signed in to Codex: Sign in to Codex… in Machines, or Refresh";
        assert_eq!(takes(&m, "codex"), Err(why.into()));
        let line = "fix it >app %atlas @codex";
        m.known.names.agents = vec!["codex".into()];
        m.update(Action::OpenCompose { text: line.into() }.sent_by(Origin::User));
        m.update(Action::ComposeSubmit { open: true }.sent_by(Origin::User));
        let said = (m.tasks.list.len(), m.compose_note(), m.compose_line().map(|l| l.to_string()));
        assert_eq!(said, (0, Some(why), Some(line.into())), "the box's own line too");
        m.update(Action::CloseCompose.sent_by(Origin::User));
        let opened = m.update(Action::HostSignIn { host: id.clone(), login: codex }.sent_by(Origin::User));
        let pane = m.hosts.signing.clone().unwrap().pane;
        assert!(opened.contains(&Effect::HostSignIn { pane, host: id.clone(), login: codex }), "{opened:?}");
        m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::System));
        let told = answer(&mut m, true, Some(true));
        assert_eq!(told, [Effect::Told { text: "Codex is signed in there: tasks can run".into() }]);
        assert_eq!((m.host_logins(&id), takes(&m, "codex")), (vec![Login::GitHub], Ok(())));
        // Signed in or out by hand, in a terminal there: asked as it closes.
        m.update(Action::HostShell { host: id.clone() }.sent_by(Origin::User));
        let shell = m.hosts.shells[0].0;
        let closed = m.update(Action::Close { pane: Some(shell) }.sent_by(Origin::User));
        assert!(closed.iter().any(|e| matches!(e, Effect::HostSignCheck { .. })), "{closed:?}");
        // Uninstalled there: nothing to sign in to. Installed, but not by its worker's last word: not run yet.
        answer(&mut m, true, Some(false));
        answer(&mut m, true, None);
        assert_eq!(m.host_logins(&id), [Login::GitHub]);
        answer(&mut m, true, Some(false));
        m.workers[0].runners.pop();
        assert_eq!(m.host_logins(&id), [Login::GitHub]);
    }

    /// Set up, a machine is one row with all it offers, its provider's never listed; one whose listing says it
    /// is down or gone offers less.
    #[test]
    fn a_machine_set_up_offers_its_acts_with_no_listing() {
        let mut m = Model::default();
        let lab = r#"{"workers": {"providers": {"lab": {"list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"], "delete": ["vms", "{id}"]}}}}"#;
        m.update(Action::SettingsRead { text: lab.into(), written: false });
        let id = |id: &str| HostId { provider: "lab".into(), id: id.into() };
        let hello = || Said::Hello {
            os: Os::Linux,
            arch: "x86_64".into(),
            runners: vec![RunnerId::Claude],
            aliases: vec!["app".into()],
            access: Default::default(),
            levels: true,
            raises: None,
            policy_rev: 2,
            offline_limit: 0,
            moves: true,
            gives: true,
            limits: true,
        };
        m.workers.push(Worker { host: Some(id("up")), ..atlas() });
        show_machines(&mut m);
        // Its link up: what is signed in there is asked, for the sign-in its row offers.
        let said = Action::WorkerSaid { worker: WorkerId(9), said: hello() };
        let asked = m.update(said.sent_by(Origin::Worker(WorkerId(9))));
        assert!(asked.contains(&Effect::HostSignCheck { host: id("up"), ask: 1 }), "{asked:?}");
        let signed = Action::HostSigned {
            host: id("up"),
            ask: 1,
            runners: [(RunnerId::Claude, Some(true))].into(),
            github: Some(Gh::Out),
        };
        m.update(signed.sent_by(Origin::System));
        assert_eq!(m.host_logins(&id("up")), [Login::GitHub]);
        let menu = |m: &Model| m.menu_items(&MenuOf::Host(id("up")));
        let all = [
            Item::MachineTask,
            Item::Terminal,
            Item::Variables,
            Item::MachineMemory,
            Item::SetUpAgain,
            Item::RemoveMachine,
            Item::DeleteMachine,
        ];
        assert_eq!(menu(&m), all[..6], "deleted once listed alone");
        assert_eq!(m.host_rows(), [id("up")]);
        // Its question outlives settings saved meanwhile, unless they change its provider.
        for (ask, text, stays) in [
            (HostAsk::Remove(WorkerId(9)), lab.to_string(), true),
            (HostAsk::Connect(id("up")), lab.to_string(), true),
            (HostAsk::Connect(id("up")), lab.replace("\"ssh\", ", "\"other\", "), false),
        ] {
            m.update(Action::HostAsk { ask: Some(ask.clone()) }.sent_by(Origin::User));
            assert!(menu(&m).is_empty(), "its question shows: {ask:?}");
            m.update(Action::SettingsRead { text, written: false });
            assert_eq!(m.hosts.asked.is_some(), stays, "{ask:?}");
            m.hosts.asked = None;
        }
        m.update(Action::SettingsRead { text: lab.into(), written: false });
        // Listed: still one row, before those not set up.
        let list = |m: &mut Model, ids: &[(&str, bool)]| {
            let host = |(at, ready): &(&str, bool)| crate::hosts::Host {
                id: id(at),
                name: at.to_string(),
                os: Os::Linux,
                ready: *ready,
                status: "x".into(),
            };
            let by = Box::new(m.workers_reach.providers["lab"].clone());
            m.update(Action::HostsRead { provider: "lab".into() }.sent_by(Origin::User));
            let result = Ok(ids.iter().map(host).collect());
            m.update(Action::HostsSaid { provider: "lab".into(), by, result }.sent_by(Origin::System));
        };
        list(&mut m, &[("new", true), ("up", false)]);
        assert_eq!(m.host_rows(), [id("up"), id("new")]);
        assert_eq!(menu(&m), all, "its link is up: it runs");
        assert_eq!(m.host_known(&id("up")).map(|h| h.name), Some("atlas".into()), "as its row names it");
        m.workers[0].link = Link::Lost { since: 0 };
        assert_eq!(
            menu(&m),
            [Item::MachineTask, Item::MachineMemory, Item::RemoveMachine, Item::DeleteMachine],
            "down"
        );
        m.update(Action::HostAsk { ask: Some(HostAsk::Delete(id("up"))) }.sent_by(Origin::User));
        assert!(m.hosts.asked.is_some());
        list(&mut m, &[("new", true)]);
        assert_eq!(m.hosts.asked, None, "its yes would do nothing");
        assert_eq!(menu(&m), [Item::MachineTask, Item::MachineMemory, Item::RemoveMachine], "gone");
        // Its provider gone from the settings: a worker as any other.
        m.update(Action::SettingsRead { text: "{}".into(), written: false });
        assert!(m.host_rows().is_empty() && m.host_known(&id("up")).is_none());
    }

    #[test]
    fn a_machines_desktop_opens_in_a_pane_for_the_user_alone() {
        use super::super::web::Page;
        let mut m = Model::default();
        let reach = |m: &mut Model, desktop: &str| {
            let ssh = r#""list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"]"#;
            let text = format!(r#"{{"workers": {{"providers": {{"lab": {{{ssh}{desktop}}}}}}}}}"#);
            m.update(Action::SettingsRead { text, written: false });
        };
        reach(&mut m, "");
        m.update(Action::ToggleSection { section: super::super::Section::Machines }.sent_by(Origin::User));
        let host = HostId { provider: "lab".into(), id: "up".into() };
        m.workers.push(Worker { host: Some(host.clone()), ..atlas() });
        let page = Page::Desktop { host: host.clone() };
        let open = Action::PageOpen { page: page.clone() };
        m.update(open.clone().sent_by(Origin::User));
        assert_eq!(m.page_pane(&page), None, "its provider names none");
        reach(&mut m, r#", "desktop": {"port": 6080}"#);
        assert_eq!(m.refusal(&open, Origin::Socket), Some(crate::hosts::USERS_DESKTOP));
        m.workers[0].link = Link::Lost { since: 0 };
        m.update(open.sent_by(Origin::User));
        assert_eq!(m.page_pane(&page), None, "its link is down");
        m.workers[0].link = Link::Up;
        let menu = Action::RowMenu { row: crate::row_menu::MenuOf::Host(host), dots: None, keys: false };
        m.update(menu.sent_by(Origin::User));
        m.update(Action::RowMenuChoose { index: Some(1) }.sent_by(Origin::User));
        let pane = m.page_pane(&page).unwrap();
        assert_eq!(m.focused, Some(pane));
        let state = serde_json::to_string(&m.panes).unwrap();
        assert!(state.contains("desktop") && !state.contains("lab"), "never which: {state}");
        assert!(!crate::agent_mode::grantable(&m.pane(pane).unwrap().kind), "no agent sees it");
    }

    /// Open editor: the user's, by the provider's command, one at a time; it asks nothing, and why it
    /// failed is said.
    #[test]
    fn a_machines_editor_opens_by_its_providers_command() {
        let mut m = Model::default();
        let host = HostId { provider: "lab".into(), id: "up".into() };
        m.workers.push(Worker { host: Some(host.clone()), link: Link::Lost { since: 0 }, ..atlas() });
        show_machines(&mut m);
        let read = |m: &mut Model, editor: &str| {
            let ssh = r#""list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"]"#;
            let text = format!(r#"{{"workers": {{"providers": {{"lab": {{{ssh}{editor}}}}}}}}}"#);
            m.update(Action::SettingsRead { text, written: false });
        };
        let ask = HostAsk::Editor(host.clone());
        let open = Action::HostDo { ask: ask.clone() };
        read(&mut m, "");
        assert!(m.update(open.clone().sent_by(Origin::User)).is_empty(), "its provider names none");
        read(&mut m, r#", "editor": ["code", "{id}"]"#);
        assert!(m.update(open.clone().sent_by(Origin::Socket)).is_empty());
        m.update(Action::HostAsk { ask: Some(ask.clone()) }.sent_by(Origin::User));
        assert_eq!(m.hosts.asked, None, "nothing to confirm");
        let menu = Action::RowMenu { row: MenuOf::Host(host.clone()), dots: None, keys: false };
        m.update(menu.sent_by(Origin::User));
        let at = m.row_menu().unwrap().1.iter().position(|item| *item == Item::Editor);
        let done = m.update(Action::RowMenuChoose { index: at }.sent_by(Origin::User));
        let Some(Effect::HostEditor { host: on, by }) = done.first() else { panic!("{done:?}") };
        assert_eq!((on, by.editor_argv(&on.id)), (&host, Some(vec!["code".into(), "up".into()])));
        assert!(m.update(open.clone().sent_by(Origin::User)).is_empty(), "one at a time");
        let failed = Action::HostDone { ask: ask.clone(), result: Err("no code here".into()) };
        m.update(failed.sent_by(Origin::System));
        assert_eq!(m.hosts.failed, Some((host.clone(), "Editor not opened: no code here".into())));
        assert_eq!(m.update(open.sent_by(Origin::User)).len(), 1);
        assert!(m.hosts.failed.is_none() && m.hosts.opening.is_some());
        // Neither its end nor the flag off and on again takes what is not its own.
        let other = Some((HostId { provider: "lab".into(), id: "b".into() }, "Access not changed".to_string()));
        m.hosts.failed = other.clone();
        let flag = |on| Action::SetFeatures { features: Features::all().with(Feature::Workers, on) };
        m.update(flag(false).sent_by(Origin::System));
        m.update(flag(true).sent_by(Origin::System));
        assert!(m.hosts.opening.is_some(), "one at a time still");
        m.hosts.failed = other.clone();
        m.update(Action::HostDone { ask, result: Ok(()) }.sent_by(Origin::System));
        assert_eq!((&m.hosts.failed, &m.hosts.opening), (&other, &None));
    }

    /// Open terminal: the user's, from its menu, beside what is there, its link up or not; kept over no
    /// restart, and no client's unless the user says so.
    #[test]
    fn a_machines_terminal_opens_for_the_user_alone() {
        let mut m = Model::default();
        let text = r#"{"workers": {"providers": {"lab": {"list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"]}}}}"#;
        m.update(Action::SettingsRead { text: text.into(), written: false });
        let host = HostId { provider: "lab".into(), id: "up".into() };
        let open = Action::HostShell { host: host.clone() };
        assert!(m.update(open.clone().sent_by(Origin::User)).is_empty(), "not set up");
        m.workers.push(Worker { host: Some(host.clone()), link: Link::Lost { since: 0 }, ..atlas() });
        assert!(m.update(open.sent_by(Origin::Socket)).is_empty());
        let split = Action::Split { axis: crate::layout::Axis::Right, kind: crate::Kind::Terminal };
        m.update(split.clone().sent_by(Origin::User));
        m.update(split.sent_by(Origin::User));
        let before = m.layout.as_ref().unwrap().leaves();
        show_machines(&mut m);
        let menu = Action::RowMenu { row: MenuOf::Host(host.clone()), dots: None, keys: false };
        m.update(menu.sent_by(Origin::User));
        let at = m.row_menu().unwrap().1.iter().position(|item| *item == Item::Terminal);
        let opened = m.update(Action::RowMenuChoose { index: at }.sent_by(Origin::User));
        let pane = m.focused.unwrap();
        assert!(opened.contains(&Effect::Opened(pane)) && opened.contains(&Effect::HostShell { pane, host }));
        let leaves = m.layout.as_ref().unwrap().leaves();
        assert!(before.len() > 1 && before.iter().all(|id| leaves.contains(id)), "the split stays: {leaves:?}");
        assert_eq!(m.shell_title(pane).as_deref(), Some("atlas"));
        // A shell here is not it: the file starts none in its place.
        let cwds = [(pane, "/Users/me/s3cret".to_string())];
        let history = crate::workbook::History { lines: vec!["s3cret".into()], ..Default::default() };
        let file = format!("{:?}", m.layout_file(&cwds, &[(pane, history)], 100));
        assert!(!file.contains("s3cret") && !file.contains("atlas"), "{file}");
        let refs = m.named_refs(&[]);
        let named = refs.iter().find(|(r, _)| r.id == Some(pane) && r.kind == crate::tasks::RefKind::Pane);
        assert!(named.is_some_and(|(r, _)| r.name == "atlas" && r.cwd.is_none()), "{refs:?}");
        // Any client's only once the user picks it.
        assert!(m.pane_reads(pane, crate::tasks::Caller::Anyone).is_err() && !m.remote_terminals().contains(&pane));
        m.agent.chosen.insert(pane, crate::agent_mode::Level::See);
        assert!(m.pane_reads(pane, crate::tasks::Caller::Anyone).is_ok());
        m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::User));
        assert!(m.hosts.shells.is_empty());
    }

    /// Variables…: names alone, the user's; one change at a time, and an older answer is not taken.
    #[test]
    fn a_machines_variables_are_the_users_to_open_and_change() {
        let mut m = Model::default();
        let text = r#"{"workers": {"providers": {"lab": {"list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"]}}}}"#;
        m.update(Action::SettingsRead { text: text.into(), written: false });
        m.update(Action::ToggleSection { section: super::super::Section::Machines }.sent_by(Origin::User));
        let host = HostId { provider: "lab".into(), id: "up".into() };
        let user = |m: &mut Model, action: Action| m.update(action.sent_by(Origin::User));
        let shell = |m: &mut Model, action: Action| m.update(action.sent_by(Origin::System));
        let act = |does| Action::HostVars { host: host.clone(), does };
        let asks = |ask, does| vec![Effect::HostVars { host: host.clone(), ask, does }];
        assert!(user(&mut m, act(VarsDo::List)).is_empty(), "not set up");
        m.workers.push(Worker { host: Some(host.clone()), ..atlas() });
        assert!(m.update(act(VarsDo::List).sent_by(Origin::Socket)).is_empty(), "only the user's");
        assert!(user(&mut m, act(VarsDo::Paste)).is_empty(), "not open");
        assert_eq!(user(&mut m, act(VarsDo::List)), asks(1, VarsDo::List));
        let said = |ask, result| Action::HostVarsSaid { ask, result };
        let names = |m: &Model| m.hosts.vars.as_ref().map(|v| (v.names.clone(), v.busy, v.why.clone()));
        assert!(user(&mut m, act(VarsDo::Paste)).is_empty(), "one at a time");
        m.update(said(1, Some(Ok(vec!["X".into()]))).sent_by(Origin::Socket));
        assert_eq!(names(&m), Some((None, true, None)), "never a client's word");
        shell(&mut m, said(1, Some(Ok(vec!["TOKEN".into()]))));
        let token = Some(vec!["TOKEN".to_string()]);
        assert_eq!(names(&m), Some((token.clone(), false, None)));
        assert!(user(&mut m, act(VarsDo::Remove("x; rm".into()))).is_empty(), "only one listed");
        assert_eq!(user(&mut m, act(VarsDo::Import)), asks(2, VarsDo::Import));
        shell(&mut m, said(1, Some(Ok(Vec::new()))));
        assert_eq!(names(&m), Some((token.clone(), true, None)), "an older answer");
        shell(&mut m, said(2, None));
        assert_eq!(names(&m), Some((token.clone(), false, None)), "no file picked");
        user(&mut m, act(VarsDo::Paste));
        shell(&mut m, said(3, Some(Err("no text".into()))));
        assert_eq!(names(&m), Some((token, false, Some("no text".into()))), "what is there stays");
        assert_eq!(user(&mut m, act(VarsDo::Remove("TOKEN".into()))), asks(4, VarsDo::Remove("TOKEN".into())));
        // Closed while it goes: no other change starts before its end, and opened again it waits for it.
        user(&mut m, Action::HostVarsClose);
        assert!(!m.host_may(&HostAsk::Connect(host.clone())), "nor is it set up again");
        assert!(user(&mut m, act(VarsDo::List)).is_empty() && user(&mut m, act(VarsDo::Paste)).is_empty());
        shell(&mut m, said(4, Some(Ok(Vec::new()))));
        assert_eq!(names(&m), Some((Some(Vec::new()), false, None)));
        user(&mut m, act(VarsDo::Paste));
        user(&mut m, Action::HostVarsClose);
        shell(&mut m, said(5, Some(Err("no answer".into()))));
        assert_eq!(m.hosts.failed, Some((host.clone(), "Its variables: no answer".into())), "said on its row");
        assert!(m.hosts.vars.is_none() && m.hosts.varying.is_empty());
        // As its menu opens them.
        let menu = Action::RowMenu { row: crate::row_menu::MenuOf::Host(host.clone()), dots: None, keys: false };
        user(&mut m, menu);
        assert_eq!(user(&mut m, Action::RowMenuChoose { index: Some(2) }), asks(6, VarsDo::List));
        // Its link down, another machine may answer in its place.
        m.workers[0].link = Link::Lost { since: 0 };
        m.update(Action::HostVarsClose.sent_by(Origin::User));
        assert!(user(&mut m, act(VarsDo::List)).is_empty() && m.hosts.vars.is_none());
        m.workers[0].link = Link::Up;
        // It goes with its section.
        user(&mut m, act(VarsDo::List));
        user(&mut m, Action::ToggleSection { section: super::super::Section::Machines });
        assert_eq!(m.hosts.vars, None);
    }

    /// Add repo…'s list: this Mac's repositories, how each stands there, and several asked for at once.
    #[test]
    fn repositories_are_picked_from_a_list_and_cloned_one_after_another() {
        let mut m = Model::default();
        let lab = r#"{"workers": {"providers": {"lab": {"list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"]}}}}"#;
        m.update(Action::SettingsRead { text: lab.into(), written: false });
        let user = |m: &mut Model, a: Action| m.update(a.sent_by(Origin::User));
        let shell = |m: &mut Model, a: Action| m.update(a.sent_by(Origin::System));
        let id = HostId { provider: "lab".into(), id: "up".into() };
        let by = Box::new(m.workers_reach.providers["lab"].clone());
        let host =
            crate::hosts::Host { id: id.clone(), name: "up".into(), os: Os::Linux, ready: true, status: "x".into() };
        user(&mut m, Action::HostsRead { provider: "lab".into() });
        shell(&mut m, Action::HostsSaid { provider: "lab".into(), by, result: Ok(vec![host]) });
        m.workers.push(Worker { host: Some(id.clone()), aliases: vec!["App".into()], ..atlas() });
        user(&mut m, Action::ToggleSection { section: crate::model::Section::Machines });
        let repo = |name: &str| crate::clone::Remote::new("octo", name).unwrap();
        assert_eq!(user(&mut m, Action::HostClone { host: id.clone() }), [Effect::HostOffers]);
        let remotes = vec![repo("web"), repo("app"), repo("api"), repo("Web")];
        assert!(m.update(Action::HostOffers { remotes: remotes.clone() }.sent_by(Origin::User)).is_empty());
        assert!(m.clone_rows().is_empty(), "the shell's alone");
        shell(&mut m, Action::HostOffers { remotes: remotes.clone() });
        let rows = |m: &Model| m.clone_rows().iter().map(|(r, s)| (r.name.clone(), *s)).collect::<Vec<_>>();
        let row = |name: &str, s| (name.to_string(), s);
        use Standing::{Cloning, New, There, Waiting};
        assert_eq!(rows(&m), [row("api", New), row("app", There), row("web", New)]);
        // One there already: said first, asked for all the same the second time.
        assert!(user(&mut m, Action::CloneChoose { index: Some(1) }).is_empty() && m.hosts.cloning.is_none());
        assert!(m.clone.as_ref().unwrap().said.as_ref().unwrap().starts_with("A folder named app is there"));
        let again = user(&mut m, Action::CloneChoose { index: Some(1) });
        assert_eq!(again, [Effect::HostClone { host: id.clone(), remote: repo("app") }]);
        shell(&mut m, Action::HostCloned { host: id.clone(), result: Err("taken".into()) });
        user(&mut m, Action::HostClone { host: id.clone() });
        shell(&mut m, Action::HostOffers { remotes: remotes.clone() });
        // A pick closes the list, one taken off does not: opened again for the next.
        let pick = |m: &mut Model, at| {
            let effects = user(m, Action::CloneChoose { index: Some(at) });
            if m.clone.is_none() {
                user(m, Action::HostClone { host: id.clone() });
                shell(m, Action::HostOffers { remotes: remotes.clone() });
            }
            effects
        };
        let clone = |name| Effect::HostClone { host: id.clone(), remote: repo(name) };
        assert_eq!(pick(&mut m, 2), [clone("web")]);
        assert_eq!(rows(&m), [row("api", New), row("app", There), row("web", Cloning)], "one order");
        assert!(pick(&mut m, 2).is_empty() && m.hosts.clones.len() == 1, "on its way: nothing to do");
        // Queued, taken off, queued again; then one that is none of this Mac's.
        for asked in [Waiting, New, Waiting] {
            assert!(pick(&mut m, 0).is_empty());
            assert_eq!(rows(&m)[0], row("api", asked));
        }
        m.clone.as_mut().unwrap().query = crate::edit::Field::new("https://github.com/octo/other", 100);
        assert_eq!(rows(&m), [row("other", New)]);
        assert!(pick(&mut m, 0).is_empty());
        m.clone.as_mut().unwrap().query = crate::edit::Field::new("AP", 100);
        assert_eq!(rows(&m), [row("api", Waiting), row("app", There)], "by what is typed");
        // A whole name is that one, never one that holds it.
        m.clone.as_mut().unwrap().query = crate::edit::Field::new("octo/ap", 100);
        assert_eq!(rows(&m), [row("ap", New), row("api", Waiting), row("app", There)]);
        m.clone.as_mut().unwrap().query = crate::edit::Field::new("", 100);
        // The keys stay on their repository as one below goes.
        m.clone.as_mut().unwrap().selected = 3;
        assert_eq!(rows(&m)[3], row("web", Cloning));
        // One that fails holds up none; the end says so once.
        let done = |result| Action::HostCloned { host: id.clone(), result };
        assert_eq!(shell(&mut m, done(Err("no".into()))), [clone("api")]);
        // Another machine set up meanwhile takes away none of it.
        m.hosts.begin(&HostId { provider: "lab".into(), id: "down".into() });
        assert_eq!(shell(&mut m, done(Ok(()))), [clone("other")]);
        assert!(matches!(shell(&mut m, done(Err("gone".into())))[..], [Effect::Failed { .. }]));
        let why = "web not cloned: no\nother not cloned: gone";
        assert_eq!(m.hosts.unclonable, Some((id.clone(), why.into())));
        assert_eq!(m.hosts.cloned, Some((id.clone(), vec!["api".into()])), "what landed stays said");
        assert!(m.hosts.cloning.is_none() && m.hosts.clones.is_empty());
        let at = m.clone.as_ref().unwrap().selected;
        assert_eq!((rows(&m).len(), rows(&m)[at].0.as_str()), (3, "web"), "`other` left the list");
        // Its worker removed: those waiting are not cloned, and it says so.
        m.clone.as_mut().unwrap().query = crate::edit::Field::new("", 100);
        assert!(pick(&mut m, 0).is_empty(), "just cloned: its worker's list is older");
        assert_eq!(pick(&mut m, 0), [clone("api")]);
        assert_eq!(m.hosts.cloned, None, "until the next is asked for");
        assert!(pick(&mut m, 2).is_empty());
        m.workers.clear();
        assert!(matches!(shell(&mut m, done(Ok(())))[..], [Effect::Failed { .. }]));
        let why = "web not cloned: that machine cannot clone now";
        assert_eq!((&m.hosts.unclonable, &m.hosts.cloning), (&Some((id.clone(), why.into())), &None));
        assert_eq!(m.hosts.cloned, None, "no row to say it on");
        // Its provider's SSH leads elsewhere: what waits is not sent there.
        m.workers.push(Worker { host: Some(id.clone()), aliases: Vec::new(), ..atlas() });
        assert_eq!(pick(&mut m, 1), [clone("app")]);
        assert_eq!(m.hosts.cloned, None, "until the next is asked for");
        assert!(pick(&mut m, 0).is_empty());
        let moved = lab.replace("\"ssh\", ", "\"other\", ");
        m.update(Action::SettingsRead { text: moved, written: false });
        assert_eq!(m.hosts.clones, [repo("app")]);
        assert!(matches!(shell(&mut m, done(Ok(())))[..], [Effect::Failed { .. }]));
        // What landed goes with its worker.
        assert_eq!(m.hosts.cloned, Some((id, vec!["app".into()])));
        let worker = m.workers[0].id;
        m.remove_worker(worker, &mut Vec::new());
        assert_eq!(m.hosts.cloned, None);
    }

    #[test]
    fn an_open_sign_in_outlives_its_feature() {
        let mut m = Model::default();
        let pane = m.home_tab("Sign in to Claude", crate::Kind::Terminal, &mut Vec::new());
        let host = HostId { provider: "lab".into(), id: "up".into() };
        let signing = Some(crate::hosts::Signing {
            pane,
            host,
            login: Login::Runner(RunnerId::Claude),
            code: None,
            failed: false,
        });
        m.hosts.signing = signing.clone();
        let off = Features::all().with(Feature::Workers, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!(m.hosts.signing, signing, "its text is still in no file");
        assert!(
            m.update(Action::Close { pane: Some(pane) }.sent_by(Origin::System))
                .iter()
                .all(|e| { !matches!(e, Effect::HostSignCheck { .. }) })
        );
        assert_eq!(m.hosts.signing, None);
    }

    #[test]
    fn the_users_check_of_a_network_writes_where_workers_reach_this_mac() {
        let mut m = Model::default();
        let read = |m: &mut Model, text: &str| m.update(Action::SettingsRead { text: text.into(), written: false });
        read(&mut m, r#"{"workers": {"port": 9000, "interfaces": ["utun4"]}}"#);
        let check = |name: &str, on| Action::MachinesReach { interface: name.into(), on };
        let save = |names: &[&str]| {
            [Effect::SaveWorkersInterfaces { interfaces: names.iter().map(|n| n.to_string()).collect() }]
        };
        assert!(m.update(check("en0", true).sent_by(Origin::Socket)).is_empty(), "only the user's");
        assert_eq!(m.update(check("en0", true).sent_by(Origin::User)), save(&["utun4", "en0"]));
        assert_eq!(m.workers_reach.interfaces, ["utun4"], "held once the file is read again");
        read(&mut m, r#"{"workers": {"port": 9000, "interfaces": ["utun4", "en0"]}}"#);
        assert_eq!((m.workers_reach.interfaces.len(), m.workers_reach.port), (2, Some(9000)));
        assert!(m.update(check("en0", true).sent_by(Origin::User)).is_empty(), "already on: nothing written");
        assert!(m.update(check("en 0", true).sent_by(Origin::User)).is_empty(), "no interface's name");
        assert_eq!(m.update(check("utun4", false).sent_by(Origin::User)), save(&["en0"]));
        // A name written by hand that is no interface's is unchecked all the same.
        read(&mut m, r#"{"workers": {"interfaces": ["Wi-Fi"]}}"#);
        assert_eq!(m.update(check("Wi-Fi", false).sent_by(Origin::User)), save(&[]));
    }

    #[test]
    fn a_new_pairing_says_connecting_and_a_key_refused_while_typing_is_said() {
        let new = Worker { link: Link::New { since: 1_000 }, ..atlas() };
        assert_eq!(new.state(2_000), State::Connecting);
        assert_eq!(new.state(1_000 + workers::RECONNECTING), State::Offline { since: 1_000 });
        let mut m = Model { pairing: Some(Pairing::Code { error: None }), ..Model::default() };
        let why = "This Mac's key: the Keychain refused".to_string();
        m.update(Action::MachinesPairing { pair: PairStep::Failed { why: why.clone() } }.sent_by(Origin::System));
        assert_eq!(m.pairing, Some(Pairing::Failed { why }), "said, with Pair again: never a typo");
    }

    #[test]
    fn a_lost_workers_lease_counts_down_only_with_jobs_and_a_limit() {
        let busy =
            Vitals { cpu: 1, cores: Vec::new(), memory: 1, ram: None, disk: None, on_battery: false, jobs: 1, at: 0 };
        let w =
            Worker { link: Link::Lost { since: 1_000 }, vitals: Some(busy.clone()), offline_limit: 60_000, ..atlas() };
        assert_eq!(w.lease_left(31_000), Some(30_000));
        assert_eq!(w.lease_left(90_000), Some(0), "past it: stopped");
        assert_eq!(Worker { offline_limit: 0, ..w.clone() }.lease_left(2_000), None, "no limit said");
        assert_eq!(Worker { link: Link::Up, ..w.clone() }.lease_left(2_000), None, "up: no lease runs");
        let idle = Vitals { jobs: 0, ..busy };
        assert_eq!(Worker { vitals: Some(idle), ..w }.lease_left(2_000), None, "no job to stop");
    }

    #[test]
    fn the_machines_section_shows_with_the_flag_alone() {
        let mut m = Model::default();
        m.update(Action::ToggleSection { section: crate::model::Section::Machines });
        assert_eq!(m.sidebar(), Some(crate::model::Section::Machines));
        assert!(crate::model::Section::Machines.tool());
        m.update(
            Action::SetFeatures { features: Features::all().with(Feature::Workers, false) }.sent_by(Origin::System),
        );
        assert_eq!(m.sidebar(), None, "the flag off closes it");
        assert!(!m.sections().contains(&crate::model::Section::Machines));
        m.update(Action::ToggleSection { section: crate::model::Section::Machines });
        assert_eq!(m.sidebar(), None, "no cell, no section");
    }

    #[test]
    fn a_started_task_is_never_re_routed() {
        let mut m = paired();
        let id = m.file("fix it".into(), 3, crate::tasks::State::Captured);
        let assign = |machine| Action::TaskMachine { task: id, machine };
        assert!(m.update(assign(Some(WorkerId(9))).sent_by(Origin::Socket)).is_empty());
        m.update(assign(Some(WorkerId(4))).sent_by(Origin::User));
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), None, "no such worker");
        m.update(assign(Some(WorkerId(9))).sent_by(Origin::User));
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), Some(WorkerId(9)));
        m.tasks.started(id, Some(1_000));
        m.update(assign(None).sent_by(Origin::User));
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), Some(WorkerId(9)));
    }

    #[test]
    fn a_workers_task_started_here_with_the_flag_off_is_this_macs() {
        let mut m = paired();
        let id = m.file("fix it".into(), 3, crate::tasks::State::Captured);
        m.update(Action::TaskMachine { task: id, machine: Some(WorkerId(9)) }.sent_by(Origin::User));
        let armed = crate::later::Runs::of(m.tasks.get(id).expect("filed"));
        assert_eq!(armed.machine, Some(WorkerId(9)), "an arm names the worker: moved, it no longer holds");
        m.update(
            Action::SetFeatures { features: Features::all().with(Feature::Workers, false) }.sent_by(Origin::System),
        );
        m.starting.push((Subject::Task(id), None));
        m.update(Action::AgentStarted { task: Subject::Task(id), session: None, at: 1 }.sent_by(Origin::System));
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), None);
        assert_eq!(m.chat(&Subject::Task(id)).expect("its chat").transcript.there, None, "its pictures are this Mac's");
    }

    /// All of a machine given to its agents: asked in its row, the user's alone; its greeting says it took.
    #[test]
    fn a_machine_is_given_whole_by_the_user_and_takes_a_task_with_no_repository() {
        let mut m = Model::default();
        let lab = r#"{"workers": {"providers": {"lab": {"list": ["vms"], "ssh": ["ssh", "{options}", "{id}", "{command}"]}}}}"#;
        m.update(Action::SettingsRead { text: lab.into(), written: false });
        let id = HostId { provider: "lab".into(), id: "up".into() };
        let by = Box::new(m.workers_reach.providers["lab"].clone());
        let (name, status) = ("up".to_string(), "x".to_string());
        let host = crate::hosts::Host { id: id.clone(), name, os: Os::Linux, ready: true, status };
        m.update(Action::HostsRead { provider: "lab".into() }.sent_by(Origin::User));
        m.update(Action::HostsSaid { provider: "lab".into(), by, result: Ok(vec![host]) }.sent_by(Origin::System));
        m.workers.push(Worker { host: Some(id.clone()), ..atlas() });
        let menu = |m: &Model| m.menu_items(&MenuOf::Host(id.clone()));
        assert_eq!(
            menu(&m),
            [
                Item::MachineTask,
                Item::Terminal,
                Item::Variables,
                Item::MachineMemory,
                Item::SetUpAgain,
                Item::RemoveMachine
            ]
        );
        let to = |access| HostAsk::Access(id.clone(), RunnerId::Claude, access);
        let full = to(Access::Full);
        let yes = Action::HostDo { ask: full.clone() };
        m.update(Action::ToggleSection { section: crate::model::Section::Machines });
        assert!(m.update(yes.clone().sent_by(Origin::User)).is_empty(), "never unasked");
        m.update(Action::HostAsk { ask: Some(full.clone()) }.sent_by(Origin::Socket));
        assert_eq!(m.hosts.asked, None, "the user's alone");
        // Codex is not there: nothing to ask of it.
        assert!(!m.host_levels(&id, RunnerId::Codex));
        // Its row's menu: the one it has checked, Full access asked first, Auto not.
        let levels = |m: &mut Model, at| {
            let row = MenuOf::Access(id.clone(), RunnerId::Claude);
            m.update(Action::RowMenu { row, dots: None, keys: false }.sent_by(Origin::User));
            let (_, items) = m.row_menu().expect("its menu");
            let labels: Vec<String> = items.iter().map(|item| m.menu_label(*item)).collect();
            (labels, m.update(Action::RowMenuChoose { index: Some(at) }.sent_by(Origin::User)))
        };
        let (labels, none) = levels(&mut m, 0);
        assert_eq!(labels, ["✓ Ask first", "Auto", "Full access…"]);
        assert!(none.is_empty() && m.hosts.asked.is_none(), "it has that");
        let (_, auto) = levels(&mut m, 1);
        let given = |access| Effect::HostAccess { host: id.clone(), runner: RunnerId::Claude, access };
        assert_eq!(auto, [given(Access::Auto)]);
        m.update(Action::HostDone { ask: to(Access::Auto), result: Ok(()) }.sent_by(Origin::System));
        assert!(levels(&mut m, 2).1.is_empty(), "asked first");
        assert_eq!(m.hosts.asked, Some(full.clone()));
        assert!(menu(&m).is_empty(), "its question shows");
        assert!(m.update(yes.clone().sent_by(Origin::Socket)).is_empty());
        // The level it has is none to change to, nor auto on an older worker.
        assert!(m.host_may(&to(Access::Auto)) && !m.host_may(&to(Access::Ask)));
        m.workers[0].levels = false;
        assert!(!m.host_may(&to(Access::Auto)) && m.host_may(&full));
        m.workers[0].levels = true;
        assert_eq!(m.update(yes.sent_by(Origin::User)), [given(Access::Full)]);
        assert!(!m.host_clones(&id) && !m.host_may(&HostAsk::Connect(id.clone())), "one change at a time");
        let done = |result| Action::HostDone { ask: full.clone(), result }.sent_by(Origin::System);
        m.update(done(Err("no".into())));
        assert_eq!(m.hosts.failed, Some((id.clone(), "Access not changed: no".into())));
        // No repository: refused before, its home after.
        let unfit = |m: &Model| m.worker_takes(&m.workers[0], None, None);
        assert!(unfit(&m).is_err());
        let hello = |access: Access| {
            let said = Said::Hello {
                os: Os::Linux,
                arch: "x86_64".into(),
                runners: vec![RunnerId::Claude],
                aliases: vec!["app".into()],
                access: [(RunnerId::Claude, access)].into(),
                levels: true,
                raises: None,
                policy_rev: 2,
                offline_limit: 0,
                moves: true,
                gives: true,
                limits: true,
            };
            Action::WorkerSaid { worker: WorkerId(9), said }.sent_by(Origin::Worker(WorkerId(9)))
        };
        m.update(hello(Access::Auto));
        assert!(unfit(&m).is_err(), "auto has no home folder");
        // Less than now stops its tasks: asked too.
        assert!(levels(&mut m, 0).1.is_empty());
        assert_eq!(m.hosts.asked.take(), Some(to(Access::Ask)));
        m.update(hello(Access::Full));
        // Lowered there while the question of less shows: it is more now, so the question goes.
        m.update(Action::HostAsk { ask: Some(to(Access::Auto)) }.sent_by(Origin::User));
        assert_eq!(m.hosts.asked, Some(to(Access::Auto)));
        m.update(hello(Access::Ask));
        assert_eq!(m.hosts.asked, None);
        m.update(hello(Access::Full));
        let codex = crate::workers::Ask { runner: Some(RunnerId::Codex), ..Default::default() };
        m.workers[0].runners.push(RunnerId::Codex);
        assert!(workers::unfit(&m.workers[0], &codex).is_some(), "one runner's home is not another's");
        m.workers[0].runners.pop();
        let w = &m.workers[0];
        assert_eq!((w.full(), w.folders, &w.aliases[..]), (true, 1, &["app".to_string()][..]));
        assert_eq!(
            (unfit(&m), menu(&m)),
            (
                Ok(()),
                vec![
                    Item::MachineTask,
                    Item::Terminal,
                    Item::Variables,
                    Item::MachineMemory,
                    Item::SetUpAgain,
                    Item::RemoveMachine
                ]
            )
        );
        for (line, alias) in [("look around %atlas", "~"), ("fix it %atlas >app", "app")] {
            m.update(Action::OpenCompose { text: line.into() });
            m.update(Action::ComposeSubmit { open: false });
            let task = m.tasks.list.last().unwrap();
            assert_eq!((task.machine, task.alias.as_deref()), (Some(WorkerId(9)), Some(alias)), "{line}");
            assert!(m.agent_start(&Subject::Task(task.id)).is_some());
        }
        // A folder it names that is not there: never its home instead.
        m.update(Action::OpenCompose { text: "fix it %atlas >nope".into() });
        let count = m.tasks.list.len();
        m.update(Action::ComposeSubmit { open: false });
        assert_eq!(m.tasks.list.len(), count);
        let known = crate::compose::Known::default();
        for line in ["fix it >nope", "fix >nope, then test", "fix it >nope."] {
            assert!(m.suggest_check(line, "atlas", &known).unwrap_err().ends_with("no >nope"), "{line}");
            m.update(Action::OpenCompose { text: format!("{line} %atlas") });
            m.update(Action::ComposeSubmit { open: false });
            assert_eq!(m.tasks.list.len(), count, "{line}");
        }
        // Picked for a task filed here in no folder, by its row or an Ask: its home; back here, none.
        let task = m.tasks.list[count - 2].id;
        let t = m.tasks.get_mut(task).unwrap();
        (t.machine, t.alias, t.repo) = (None, None, None);
        for (machine, alias) in [(Some(WorkerId(9)), Some("~")), (None, None)] {
            m.update(Action::TaskMachine { task, machine }.sent_by(Origin::User));
            assert_eq!(m.tasks.get(task).and_then(|t| t.alias.as_deref()), alias);
        }
        m.update(Action::ToggleSection { section: crate::model::Section::Machines });
        m.update(hello(Access::Ask));
        assert!(unfit(&m).is_err() && !m.workers[0].shares("~"), "taken back");
        // Picked before it said so: its home once it does.
        m.update(Action::TaskMachine { task, machine: Some(WorkerId(9)) }.sent_by(Origin::User));
        assert_eq!(m.tasks.get(task).and_then(|t| t.alias.as_deref()), None);
        m.update(hello(Access::Full));
        assert_eq!(m.tasks.get(task).and_then(|t| t.alias.as_deref()), Some("~"));
    }

    #[test]
    fn a_tag_in_the_users_line_picks_the_worker_and_is_kept() {
        let mut m = paired();
        let app =
            crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: Vec::new() };
        m.repos.push(app);
        let draft = m.draft("build the .exe %atlas >app");
        assert_eq!((draft.title.as_str(), draft.machine.as_deref()), ("build the .exe", Some("atlas")));
        assert_eq!(m.machine_for(&draft).reason, "→ atlas · tagged");
        assert_eq!(m.machine_for(&m.draft("build the .exe >app")).reason, "→ atlas · mentions .exe");
        // A tag of a worker without the repository leaves it here, and says why.
        assert_eq!(m.machine_for(&m.draft("fix it %atlas")).reason, "→ this Mac · atlas needs a repository");
        m.update(Action::OpenCompose { text: "build the .exe %atlas >app".into() });
        m.update(Action::ComposeSubmit { open: false });
        let task = m.tasks.list.last().cloned();
        assert_eq!(task.as_ref().and_then(|t| t.machine), Some(WorkerId(9)));
        let json = serde_json::to_value(&task).unwrap_or_default();
        assert_eq!(json["machine"], 9);
        let back: crate::tasks::Task = serde_json::from_value(json).expect("a task file");
        assert_eq!(back.machine, Some(WorkerId(9)));
        // Its start is the shell's to send to the worker, once: started, nothing here resumes it.
        let id = task.as_ref().map_or(0, |t| t.id);
        assert!(matches!(m.agent_start(&Subject::Task(id)), Some((crate::agents::Start::New(_), _))));
        m.tasks.started(id, Some(1_000));
        assert_eq!(m.agent_start(&Subject::Task(id)), None);
        // A suggestion alone moves nothing; the newest task of the repository ran here.
        m.update(Action::OpenCompose { text: "build the .exe >app".into() });
        m.update(Action::ComposeSubmit { open: false });
        assert_eq!(m.tasks.list.last().and_then(|t| t.machine), None);
        assert_eq!(m.machine_for(&m.draft("fix it >app")).reason, "→ this Mac");
        // With the flag off, `%atlas` is a word of the title.
        m.update(
            Action::SetFeatures { features: Features::all().with(Feature::Workers, false) }.sent_by(Origin::System),
        );
        assert_eq!(m.draft("build it %atlas").title, "build it %atlas");
        assert_eq!(m.machine_for(&m.draft("build the .exe >app")).machine, None);
    }

    fn repo(name: &str) -> crate::repos::Repo {
        crate::repos::Repo { name: name.into(), path: format!("/code/{name}"), branch: None, worktrees: Vec::new() }
    }

    /// The owner's case: `%atlas` alone, with no folder it shares to run in, started on this Mac and said nothing.
    #[test]
    fn a_line_for_a_machine_that_cannot_take_it_is_kept_and_says_why() {
        let mut m = paired();
        m.workers[0].aliases = vec!["spike".into(), "hello".into()];
        m.workers[0].folders = 2;
        m.repos = vec![repo("app"), repo("hello")];
        m.known.names.agents = vec!["claude".into(), "codex".into()];
        let submit = |m: &mut Model, text: &str| {
            m.update(Action::OpenCompose { text: text.into() });
            m.update(Action::ComposeSubmit { open: true });
            let line = m.compose_line().map(|l| l.to_string());
            let said = (m.tasks.list.len(), m.compose_note().map(String::from), line);
            if said.2.is_some() {
                m.update(Action::CloseCompose);
            }
            said
        };
        let kept = |why: &str, line: &str| (0, Some(why.to_string()), Some(line.to_string()));
        let line = "what is here %atlas";
        assert_eq!(submit(&mut m, line), kept("atlas: pick its folder: >spike, >hello", line));
        let line = "what is here %atlas >app";
        assert_eq!(submit(&mut m, line), kept("atlas has no app: pick >spike, >hello", line));
        let line = "what is here %atlas >hello @codex";
        assert_eq!(submit(&mut m, line), kept("atlas has no codex: pick another agent or machine", line));
        m.workers[0].aliases.clear();
        m.workers[0].folders = 0;
        let line = "what is here %atlas";
        assert_eq!(submit(&mut m, line), kept("atlas shares no folder yet: clone or share one in Machines", line));
        // Not heard from since the app started: what it has is not known.
        let up = m.workers[0].clone();
        (m.workers[0].link, m.workers[0].runners) = (Link::New { since: 0 }, Vec::new());
        assert_eq!(submit(&mut m, line), kept("atlas has not connected yet: try again once it is online", line));
        m.workers[0] = up;
        // The only folder it shares needs no naming.
        (m.workers[0].aliases, m.workers[0].folders) = (vec!["hello".into()], 1);
        assert_eq!(submit(&mut m, "what is here %atlas"), (1, None, None));
        let task = m.tasks.list.last().expect("filed");
        assert_eq!((task.machine, task.alias.as_deref()), (Some(WorkerId(9)), Some("hello")));
    }

    #[test]
    fn the_box_offers_each_machine_and_the_folders_it_shares() {
        let mut m = Model::default();
        m.repos = vec![repo("app"), repo("hello")];
        m.update(Action::OpenCompose { text: "tidy %at".into() });
        assert!(!m.compose_pickers().contains(&'%') && m.dropdown().is_none(), "none paired: a % is text");
        m.update(Action::WorkerPaired { worker: atlas() }.sent_by(Origin::User));
        m.workers[0].aliases = vec!["hello".into(), "spike".into()];
        m.workers[0].folders = 2;
        m.update(Action::OpenCompose { text: "tidy".into() });
        assert_eq!(m.compose_choices().and_then(|c| c.machine).as_deref(), Some("this Mac"));
        let names = |m: &Model, mark| m.picker_rows(mark).into_iter().map(|r| r.name).collect::<Vec<_>>();
        assert_eq!(names(&m, '%'), ["this Mac", "atlas"]);
        m.update(Action::ComposePick { mark: '>', name: Some("app".into()) });
        m.update(Action::ComposePick { mark: '%', name: Some("atlas".into()) });
        let choices = m.compose_choices().expect("open");
        assert_eq!((choices.machine.as_deref(), choices.place), (Some("atlas"), None), "app is not on it");
        assert_eq!(names(&m, '>'), ["hello", "spike"]);
        assert_eq!(m.compose_where(), None, "no worktree of this Mac's");
        m.update(Action::ComposePick { mark: '>', name: Some("spike".into()) });
        m.update(Action::ComposeSubmit { open: true });
        let task = m.tasks.list.last().cloned().expect("filed");
        assert_eq!((task.machine, task.alias.as_deref()), (Some(WorkerId(9)), Some("spike")));
        // Typed, its name is completed; this Mac picked takes the tag out.
        m.update(Action::OpenCompose { text: "tidy %at".into() });
        assert_eq!(m.dropdown().map(|menu| menu.mark), Some('%'));
        m.update(Action::CloseCompose);
        m.update(Action::OpenCompose { text: "tidy %atlas".into() });
        m.update(Action::ComposePick { mark: '%', name: None });
        assert_eq!(m.compose_line().map(|l| l.trim().to_string()).as_deref(), Some("tidy"));
        assert_eq!(m.compose_choices().and_then(|c| c.machine).as_deref(), Some("this Mac"));
    }

    /// The row as drawn on another machine: its name, and its folder alone, filled in or still to pick.
    #[test]
    fn the_boxs_row_says_the_machine_and_its_folder() {
        let mut m = paired();
        let row = |m: &Model, mark| m.compose_shown().into_iter().find(|s| s.mark == mark).map(|s| (s.label, s.set));
        m.update(Action::OpenCompose { text: "build it".into() });
        assert_eq!(row(&m, '%'), Some(("this Mac".into(), false)));
        m.workers[0].aliases = vec!["app".into()];
        m.workers[0].folders = 1;
        m.update(Action::ComposePick { mark: '%', name: Some("atlas".into()) });
        assert_eq!((row(&m, '%'), row(&m, '>')), (Some(("on atlas".into(), true)), Some(("app".into(), false))));
        m.workers[0].folders = 2;
        assert_eq!(row(&m, '>'), Some(("pick a folder".into(), false)));
    }

    /// A client neither picks the machine nor sends a line there, and what names one never runs here instead.
    #[test]
    fn only_the_user_sends_a_line_to_a_machine() {
        let mut m = paired();
        m.repos = vec![repo("app")];
        m.update(Action::OpenCompose { text: "tidy >app".into() });
        m.update(Action::ComposePick { mark: '%', name: Some("atlas".into()) }.sent_by(Origin::Socket));
        assert_eq!(m.compose_choices().and_then(|c| c.machine).as_deref(), Some("this Mac"));
        m.update(Action::ComposePick { mark: '%', name: Some("atlas".into()) });
        m.update(Action::ComposePick { mark: '@', name: Some("claude-haiku-5-5".into()) }.sent_by(Origin::Socket));
        assert_eq!(m.compose_picked.agent, None, "nor what it is there");
        m.update(Action::ComposeSubmit { open: true }.sent_by(Origin::Socket));
        let said = "only a line you wrote runs on atlas: write it again, or pick this Mac";
        assert!(m.tasks.list.is_empty() && m.compose.is_some(), "its ↵");
        m.update(Action::ComposeSubmit { open: true });
        assert_eq!(m.tasks.list.last().and_then(|t| t.machine), Some(WorkerId(9)), "the user's");
        // What it picked before the user named the machine goes when the user picks it.
        let mut m = paired();
        m.known.names.agents = vec!["claude".into(), "codex".into()];
        m.update(Action::OpenCompose { text: "tidy %atlas".into() });
        m.compose_picked.agent = Some("codex".into());
        m.compose_picked.theirs = true;
        m.update(Action::ComposeSubmit { open: true });
        assert!(m.compose_note().is_some_and(|why| why.starts_with("an agent changed")), "{:?}", m.compose_note());
        m.update(Action::ComposePick { mark: '%', name: Some("atlas".into()) });
        assert_eq!((m.compose_picked.agent.as_ref(), m.compose_picked.theirs), (None, false));
        m.update(Action::ComposePick { mark: '%', name: None });
        m.update(Action::ComposePick { mark: '!', name: Some("high".into()) }.sent_by(Origin::Socket));
        assert!(m.compose_picked.theirs, "a client's pick is kept as its own");
        let mut m = paired();
        m.repos = vec![repo("app")];
        m.update(Action::OpenCompose { text: "tidy %atlas >app".into() }.sent_by(Origin::Socket));
        m.update(Action::ComposeSubmit { open: true });
        assert_eq!((m.tasks.list.len(), m.compose_note()), (0, Some(said)), "its words");
        m.update(Action::ComposePick { mark: '%', name: None });
        m.update(Action::ComposeSubmit { open: true });
        assert_eq!((m.tasks.list.len(), m.tasks.list[0].machine), (1, None), "this Mac, as the user picked");
    }

    /// Memory in a machine's menu opens its notes, made first with their heading: the user's alone.
    #[test]
    fn a_machines_memory_opens_for_the_user_alone() {
        let mut m = paired();
        m.update(Action::SetSavedAgents { saved: Vec::new(), dir: Some("/h/agents".into()) }.sent_by(Origin::System));
        m.update(Action::ToggleSection { section: crate::model::Section::Machines });
        let row = MenuOf::Machine(WorkerId(9));
        m.update(Action::RowMenu { row, dots: None, keys: false }.sent_by(Origin::User));
        assert_eq!(m.row_menu().unwrap().1[1], Item::MachineMemory);
        let path = "/h/machines/atlas.md".to_string();
        let seed = Effect::AgentSeed { path: path.clone(), text: crate::memory::seed("atlas") };
        let pick = Action::RowMenuChoose { index: Some(1) };
        assert!(!m.update(pick.clone().sent_by(Origin::Socket)).contains(&seed), "a client's pick opens none");
        assert!(m.update(pick.sent_by(Origin::User)).contains(&seed));
        assert!(m.panes.iter().any(|pane| pane.kind == crate::Kind::File { path: path.clone() }));
    }

    /// ⋯ on a machine's row is a menu as every row's: Unpair… and Delete machine… ask, and only their yes does it.
    #[test]
    fn a_machines_menu_asks_before_it_removes_or_deletes() {
        let mut m = paired();
        let menu = |m: &mut Model, row: &MenuOf, by| {
            m.update(Action::RowMenu { row: row.clone(), dots: None, keys: false }.sent_by(by));
            m.row_menu().map(|(_, items)| items.to_vec())
        };
        let of = MenuOf::Machine(WorkerId(9));
        assert_eq!(menu(&mut m, &of, Origin::User), None, "Machines is not on show");
        m.update(Action::ToggleSection { section: crate::model::Section::Machines });
        assert_eq!(menu(&mut m, &of, Origin::Socket), None, "the user's alone");
        assert_eq!(
            menu(&mut m, &of, Origin::User),
            Some(vec![Item::MachineTask, Item::MachineMemory, Item::RemoveMachine])
        );
        m.update(Action::RowMenuChoose { index: Some(2) });
        let asked = Some(HostAsk::Remove(WorkerId(9)));
        assert_eq!((&m.hosts.asked, m.workers.len()), (&asked, 1), "asked");
        assert_eq!(menu(&mut m, &of, Origin::User), None, "its question shows: no menu over it");
        m.update(Action::ToggleSection { section: crate::model::Section::Machines });
        assert_eq!(m.hosts.asked, None, "its question went with the section");
        m.update(Action::ToggleSection { section: crate::model::Section::Machines });
        m.update(Action::HostAsk { ask: asked.clone() });
        m.update(Action::HostDo { ask: HostAsk::Remove(WorkerId(9)) }.sent_by(Origin::Socket));
        assert_eq!(m.workers.len(), 1, "a client's yes is none");
        m.update(Action::HostDo { ask: HostAsk::Remove(WorkerId(9)) });
        assert!(m.workers.is_empty() && m.hosts.asked.is_none());
    }

    /// A folder taken for this Mac, a `>` nobody has, or more folders than have a tag: asked for, never guessed.
    #[test]
    fn a_machines_folder_is_guessed_only_when_nothing_else_was_asked() {
        let mut m = paired();
        m.repos = vec![repo("app")];
        m.workers[0].aliases = vec!["hello".into()];
        // Its `./` folder is the repository's this Mac has: the box asks for it as it reads the machine's.
        m.update(Action::OpenCompose { text: "read ./docs/ ".into() });
        m.update(Action::ComposePick { mark: '>', name: Some("app".into()) });
        let taken = super::super::Taken { typed: "./docs/".into(), place: "/code/app/docs".into(), repo: None };
        m.compose_folder = Some(taken);
        m.update(Action::ComposePick { mark: '%', name: Some("atlas".into()) });
        assert_eq!(m.compose_draft().and_then(|d| d.repo), None);
        assert_eq!(
            m.box_refused(),
            Some("only a line you wrote runs on atlas: write it again, or pick this Mac".into())
        );
        m.update(Action::ComposeSubmit { open: true });
        assert_eq!(m.compose_note(), Some("atlas: pick its folder: >hello"));
        let said = |m: &mut Model, text: &str| {
            m.update(Action::CloseCompose);
            m.update(Action::OpenCompose { text: text.into() });
            m.update(Action::ComposeSubmit { open: true });
            m.compose_note().map(str::to_string)
        };
        assert_eq!(said(&mut m, "fix it %atlas >web").as_deref(), Some("atlas: pick its folder: >hello"));
        m.workers[0].folders = 2;
        assert_eq!(said(&mut m, "fix it %atlas").as_deref(), Some("atlas: pick its folder: >hello"));
        m.workers[0].aliases.clear();
        let none = "atlas shares no folder a > tag can name: rename one there";
        assert_eq!(said(&mut m, "fix it %atlas").as_deref(), Some(none));
        assert!(m.tasks.list.is_empty());
    }

    /// One runner given all of a machine takes no folder from another's task.
    #[test]
    fn a_folder_is_guessed_by_the_tasks_own_runner() {
        let mut m = paired();
        m.workers[0].runners.push(RunnerId::Codex);
        m.workers[0].access = [(RunnerId::Codex, Access::Full)].into();
        m.update(Action::OpenCompose { text: "fix it %atlas".into() });
        assert_eq!(m.compose_draft().and_then(|d| d.repo).as_deref(), Some("app"));
        m.workers[0].access = [(RunnerId::Claude, Access::Full)].into();
        assert_eq!(m.compose_draft().and_then(|d| d.repo), None, "its home");
        m.update(Action::ComposeSubmit { open: true });
        assert_eq!(m.tasks.list.last().and_then(|t| t.alias.as_deref()), Some("~"));
    }

    /// Picked, then removed in Machines: said, never this Mac by itself.
    #[test]
    fn a_picked_machine_that_was_removed_is_not_this_mac() {
        let mut m = paired();
        m.update(Action::OpenCompose { text: "replace %s and %PATH%".into() });
        m.update(Action::ComposePick { mark: '%', name: Some("atlas".into()) });
        assert_eq!(m.compose_line().map(String::as_str), Some("replace %s and %PATH%"), "the user's words stay");
        remove(&mut m, WorkerId(9));
        assert_eq!(m.compose_choices().and_then(|c| c.machine).as_deref(), Some("atlas"));
        m.update(Action::ComposeSubmit { open: true });
        let said = Some("atlas is no longer paired: pick another machine");
        assert_eq!((m.tasks.list.len(), m.compose_note()), (0, said));
        m.update(Action::ComposePick { mark: '%', name: None });
        m.update(Action::ComposeSubmit { open: true });
        assert_eq!((m.tasks.list.len(), m.tasks.list[0].machine), (1, None));
        assert!(!m.tag_keys().any(|(key, _)| key == "%"), "none paired");
    }

    /// `?` on a machine: its agent's level there, or one for this task alone, the user's own pick.
    #[test]
    fn a_task_on_a_machine_may_have_a_level_of_its_own() {
        let mut m = paired();
        let open = |m: &mut Model, line: &str| {
            m.update(Action::CloseCompose);
            m.update(Action::OpenCompose { text: line.into() });
        };
        let line = "fix it %atlas >app";
        open(&mut m, line);
        assert!(!m.compose_pickers().contains(&'?'), "an older worker has none");
        let shown = |m: &mut Model, raises| {
            m.workers[0].raises = Some(raises);
            m.update(Action::ComposePicker { mark: Some('?') });
            let menu = m.picker_menu().expect("open");
            let rows: Vec<String> = menu.rows.iter().map(|row| row.name.clone()).collect();
            m.update(Action::ComposePicker { mark: Some('?') });
            rows
        };
        assert_eq!(shown(&mut m, false), ["default · ask first", "ask first"]);
        assert_eq!(shown(&mut m, true), ["default · ask first", "ask first", "auto", "full access"]);
        let pick = |m: &mut Model, name: &str| m.update(Action::ComposePick { mark: '?', name: Some(name.into()) });
        // A client's pick is none.
        m.update(Action::ComposePick { mark: '?', name: Some("full access".into()) }.sent_by(Origin::Socket));
        assert_eq!(m.compose_picked.access, None);
        pick(&mut m, "full access");
        // Taken back there since: said, never started at another.
        m.workers[0].raises = Some(false);
        m.update(Action::ComposeSubmit { open: true });
        let said = "atlas cannot give a task full access of its own: pick its default";
        assert_eq!((m.tasks.list.len(), m.compose_note()), (0, Some(said)));
        m.workers[0].raises = Some(true);
        m.update(Action::ComposeSubmit { open: true });
        let last = |m: &Model| m.tasks.list.last().map(|task| (task.machine, task.access));
        assert_eq!(last(&m), Some((Some(WorkerId(9)), Some(Access::Full))));
        // The next has its agent's again.
        open(&mut m, line);
        m.update(Action::ComposeSubmit { open: true });
        assert_eq!(last(&m), Some((Some(WorkerId(9)), None)));
        // The home folder is full access's.
        m.workers[0].access = [(RunnerId::Claude, Access::Full)].into();
        open(&mut m, "look around %atlas");
        pick(&mut m, "ask first");
        m.update(Action::ComposeSubmit { open: true });
        assert_eq!(m.compose_note(), Some("atlas runs ask first in a shared folder alone: name one"));
        // Moved elsewhere: more was for that machine, less stays.
        let id = m.tasks.list.last().unwrap().id;
        for (access, kept) in [(Access::Full, None), (Access::Ask, Some(Access::Ask))] {
            m.tasks.set_machine(id, Some(WorkerId(9)));
            m.tasks.set_access(id, Some(access));
            m.tasks.set_machine(id, Some(WorkerId(10)));
            assert_eq!(m.tasks.get(id).unwrap().access, kept);
        }
    }

    /// Its file never has more than was picked, nor gives more than its agent's level.
    #[test]
    fn a_tasks_file_only_ever_asks() {
        let read = |access| {
            let mut m = paired();
            m.update(Action::OpenCompose { text: "fix it".into() });
            m.update(Action::ComposeSubmit { open: true });
            let mut task = m.tasks.list.pop().expect("filed");
            task.access = access;
            let text = serde_json::to_string(&task).unwrap();
            serde_json::from_str::<crate::tasks::Task>(&text).unwrap().access
        };
        assert_eq!([None, Some(Access::Full)].map(read), [None, None]);
        assert_eq!([Access::Ask, Access::Auto].map(|a| read(Some(a))), [Some(Access::Ask); 2]);
    }

    /// The quick note's ⌘↵ starts it, so it says why too; a routine's line is written here, whatever it names.
    #[test]
    fn the_other_boxes_never_send_or_start_a_machines_line_by_mistake() {
        let mut m = paired();
        m.workers[0].aliases.push("spike".into());
        m.workers[0].folders = 2;
        m.update(Action::QuickOpen { now: 600_000, word: "10:00".into(), transcript: None });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("fix it %atlas ".into()) });
        m.update(Action::ComposeSubmit { open: true });
        assert_eq!((m.tasks.list.len(), m.compose_note()), (0, Some("atlas: pick its folder: >app, >spike")));
        let mut m = paired();
        m.update(Action::OpenCompose { text: "check it %atlas".into() });
        m.compose_routine = true;
        assert!(m.compose_draft().is_some_and(|d| d.machine.is_none() && d.repo.is_none()));
        assert!(!m.box_sends() && !m.compose_pickers().contains(&'%'));
    }

    /// A folder of the worker's named as a worktree here is that folder; its task gets a workspace of its own.
    #[test]
    fn a_workers_own_folder_name_wins_over_a_worktree_here() {
        let mut m = paired();
        let mut app = repo("app");
        app.worktrees.push(crate::repos::Worktree {
            name: "staging".into(),
            path: "/code/.wt/staging".into(),
            branch: None,
            locked: false,
        });
        m.repos = vec![app];
        m.workers[0].aliases.push("staging".into());
        m.workers[0].folders = 2;
        m.repo_dirs.worktrees = Some("/code/.wt".into());
        m.update(Action::OpenCompose { text: "tidy %atlas >staging".into() });
        assert!(m.compose_joined().is_none() && m.box_worktree().is_none());
        m.update(Action::ComposeSubmit { open: true });
        let task = m.tasks.list.last().expect("filed");
        assert_eq!((task.machine, task.alias.as_deref()), (Some(WorkerId(9)), Some("staging")));
    }

    /// A repository only the worker has (`>winapp`, no such one here): the tag routes it there,
    /// and the task keeps the alias.
    #[test]
    fn a_repository_only_a_worker_has_routes_there_by_its_alias() {
        let mut m = paired();
        m.workers[0].aliases = vec!["winapp".into()];
        let draft = m.draft("build it >winapp");
        assert_eq!((draft.title.as_str(), draft.repo.as_deref()), ("build it", Some("winapp")));
        assert_eq!(m.machine_for(&draft).reason, "→ atlas · only it has winapp");
        m.update(Action::OpenCompose { text: "build it %atlas >winapp".into() });
        m.update(Action::ComposeSubmit { open: false });
        let task = m.tasks.list.last().cloned().expect("filed");
        assert_eq!((task.machine, task.alias.as_deref(), task.repo), (Some(WorkerId(9)), Some("winapp"), None));
        // No worker picked, or the worker removed: the repository named stays.
        m.update(Action::OpenCompose { text: "build it >winapp".into() });
        m.update(Action::ComposeSubmit { open: false });
        let alone = m.tasks.list.last().cloned().expect("filed");
        assert_eq!((alone.machine, alone.alias.as_deref()), (None, Some("winapp")));
        m.workers.push(Worker { id: WorkerId(10), name: "zeus".into(), ..m.workers[0].clone() });
        assert_eq!(m.machine_for(&m.draft("test it >winapp")).machine, None, "two have it; none chosen last");
        m.tasks.set_machine(alone.id, Some(WorkerId(10)));
        assert_eq!(
            m.machine_for(&m.draft("test it >winapp")).reason,
            "→ zeus · last chosen for it",
            "the alias's last"
        );
        // A worktree's name asks the worker for its repository.
        let wt = crate::repos::Worktree {
            name: "brisk-otter".into(),
            path: "/code/.wt/brisk-otter".into(),
            branch: None,
            locked: false,
        };
        let app = crate::repos::Repo {
            name: "winapp".into(),
            path: "/code/winapp".into(),
            branch: None,
            worktrees: vec![wt],
        };
        m.repos.push(app);
        assert_eq!(m.machine_for(&m.draft("fix it %atlas >brisk-otter")).reason, "→ atlas · tagged");
        remove(&mut m, WorkerId(9));
        let task = m.tasks.get(task.id).cloned().expect("kept");
        assert_eq!((task.machine, task.alias.as_deref()), (None, Some("winapp")));
    }

    /// A worker's task filed for a repository this Mac also has, by a worktree's name: it keeps the
    /// repository's alias, makes no worktree here, is drawn natively and never switches to a
    /// terminal; once it ran, nothing starts it again, the flag on or off.
    #[test]
    fn a_workers_task_keeps_its_repositorys_alias_and_runs_only_there() {
        let with_app = || {
            let mut m = paired();
            let wt = crate::repos::Worktree {
                name: "brisk-otter".into(),
                path: "/code/.wt/brisk-otter".into(),
                branch: None,
                locked: false,
            };
            let app =
                crate::repos::Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees: vec![wt] };
            m.repos.push(app);
            m.repo_dirs.worktrees = Some("/code/.wt".into());
            m
        };
        let mut m = with_app();
        // Here, its line makes a worktree; for the worker, none.
        let mut here = with_app();
        here.update(Action::OpenCompose { text: "fix it >app".into() });
        let effects = here.update(Action::ComposeSubmit { open: true });
        assert!(effects.iter().any(|e| matches!(e, Effect::AddWorktree { .. })), "{effects:?}");
        m.update(Action::OpenCompose { text: "fix it %atlas >brisk-otter".into() });
        let effects = m.update(Action::ComposeSubmit { open: true });
        let task = m.tasks.list.last().cloned().expect("filed");
        assert_eq!((task.machine, task.alias.as_deref()), (Some(WorkerId(9)), Some("app")));
        assert!(!effects.iter().any(|e| matches!(e, Effect::AddWorktree { .. })), "{effects:?}");
        let subject = Subject::Task(task.id);
        assert_eq!(m.talk_view(&subject), crate::transcript::View::Native);
        m.tasks.started(task.id, Some(1_000));
        assert_eq!(m.agent_start(&subject), None);
        m.update(
            Action::SetFeatures { features: Features::all().with(Feature::Workers, false) }.sent_by(Origin::System),
        );
        assert_eq!(m.agent_start(&subject), None, "never again here");
    }

    #[test]
    fn a_windows_variable_and_a_clients_tag_stay_in_the_title() {
        let mut m = paired();
        m.workers[0].name = "path".into();
        assert_eq!(m.draft("inspect %PATH% here").title, "inspect %PATH% here");
        assert_eq!(m.draft("inspect %path, then").machine.as_deref(), Some("path"));
        let id = m.file_line("fix it %path", Some(m.known.clone()));
        let task = id.and_then(|id| m.tasks.get(id)).expect("filed");
        assert_eq!((task.title.as_str(), task.machine), ("fix it %path", None), "a client's line routes nothing");
    }

    #[test]
    fn a_reconnect_drops_old_vitals_and_bad_aliases() {
        let mut m = paired();
        let busy =
            Vitals { cpu: 1, cores: Vec::new(), memory: 1, ram: None, disk: None, on_battery: false, jobs: 2, at: 5 };
        let said = |said| Action::WorkerSaid { worker: WorkerId(9), said }.sent_by(Origin::Worker(WorkerId(9)));
        m.update(said(Said::Vitals(busy)));
        let aliases = vec!["app".into(), "/etc".into(), "a b".into(), "x".repeat(MAX_TAG + 1)];
        let hello = Said::Hello {
            access: Default::default(),
            levels: true,
            raises: None,
            os: Os::Windows,
            arch: "x".into(),
            runners: vec![],
            aliases,
            policy_rev: 2,
            offline_limit: 0,
            moves: true,
            gives: true,
            limits: false,
        };
        m.update(said(hello));
        assert_eq!((m.workers[0].vitals.clone(), m.workers[0].aliases.clone()), (None, vec!["app".to_string()]));
        assert_eq!(m.workers[0].folders, 4, "each listed: a folder shared, if not taggable");
        assert_eq!(m.workers[0].state(6), State::Online);
    }

    #[test]
    fn removing_a_worker_frees_its_unstarted_tasks() {
        let mut m = paired();
        let (waiting, ran) = (
            m.file("a".into(), 3, crate::tasks::State::Captured),
            m.file("b".into(), 3, crate::tasks::State::Captured),
        );
        for id in [waiting, ran] {
            m.update(Action::TaskMachine { task: id, machine: Some(WorkerId(9)) }.sent_by(Origin::User));
        }
        m.tasks.started(ran, Some(1_000));
        remove(&mut m, WorkerId(9));
        assert_eq!(m.tasks.get(waiting).and_then(|t| t.machine), None);
        assert_eq!(m.tasks.get(ran).and_then(|t| t.machine), Some(WorkerId(9)), "a started task is never re-routed");
    }

    #[test]
    fn a_task_whose_worktree_is_being_made_is_not_re_routed() {
        let mut m = paired();
        let id = m.file("a".into(), 3, crate::tasks::State::Captured);
        let making = super::super::worktrees::Making {
            task: id,
            asked: "1".into(),
            branch: "b".into(),
            bug: false,
            repo: "/code/app".into(),
            root: "/code".into(),
            seed: 0,
            refused: Vec::new(),
            from: None,
            with: Vec::new(),
            tail: String::new(),
            why: None,
            there: false,
        };
        m.making.push(making);
        m.update(Action::TaskMachine { task: id, machine: Some(WorkerId(9)) }.sent_by(Origin::User));
        assert_eq!(m.tasks.get(id).and_then(|t| t.machine), None);
    }

    /// The folder typed for a machine is the user's: a project's + puts no linked repository over it.
    #[test]
    fn a_projects_plus_keeps_the_machine_and_folder_a_kept_line_names() {
        use crate::note_front::{Front, NoteLink, To};
        let mut m = paired();
        m.repos =
            vec![crate::repos::Repo { path: "/code/web".into(), name: "web".into(), branch: None, worktrees: vec![] }];
        let links = vec![NoteLink { text: "~/code/web".into(), place: To::Folder("/code/web".into()) }];
        let project = crate::projects::Project {
            path: "/n/projects/sync".into(),
            title: "Sync".into(),
            note: None,
            modified: 1,
            front: Front { links, ..Default::default() },
        };
        let set = Action::SetProjects { unread: false, on: true, listed: vec![project], areas: vec![], ideas: None };
        m.update(set.sent_by(Origin::System));
        m.update(Action::OpenCompose { text: "fix zoom >app %atlas".into() });
        m.put_compose_aside();
        m.update(Action::ProjectNewTask { path: "/n/projects/sync".into() });
        let draft = m.compose_draft().unwrap();
        let of = (draft.repo.as_deref(), draft.machine.as_deref(), draft.project.as_deref());
        assert_eq!(of, (Some("app"), Some("atlas"), Some("sync")));
        assert_eq!(m.compose_line().map(String::as_str), Some("fix zoom >app %atlas"));
    }

    #[test]
    fn a_machines_new_task_opens_the_box_with_it_picked_for_the_user_alone() {
        let mut m = paired();
        m.update(Action::ToggleSection { section: crate::model::Section::Machines });
        let open = Action::MachineNewTask { worker: WorkerId(9) };
        for origin in [Origin::Socket, Origin::System] {
            m.update(open.clone().sent_by(origin));
            assert_eq!(m.compose_line(), None);
        }
        let row = crate::row_menu::MenuOf::Machine(WorkerId(9));
        assert_eq!(m.menu_items(&row)[0], crate::row_menu::Item::MachineTask);
        m.update(Action::RowMenu { row, dots: None, keys: false });
        m.update(Action::RowMenuChoose { index: Some(0) });
        assert_eq!(m.compose_line().map(String::as_str), Some(""));
        assert_eq!(m.compose_picked.machine.as_deref(), Some("atlas"));
        // One gone since: nothing opens.
        m.update(Action::ComposeEscape);
        m.update(Action::MachineNewTask { worker: WorkerId(7) });
        assert_eq!(m.compose_line(), None);
        // A line kept in the box keeps its words; the machine is the row's, not the one it named.
        let second = Worker { id: WorkerId(8), name: "birch".into(), ..atlas() };
        m.update(Action::WorkerPaired { worker: second }.sent_by(Origin::User));
        m.update(Action::OpenCompose { text: "fix zoom %birch".into() });
        m.put_compose_aside();
        m.update(open);
        let draft = m.compose_draft().unwrap();
        assert_eq!((draft.title.as_str(), draft.machine.as_deref()), ("fix zoom", Some("atlas")));
        // The box open: another machine's button picks that one, the words kept.
        m.update(Action::MachineNewTask { worker: WorkerId(8) });
        let draft = m.compose_draft().unwrap();
        assert_eq!((draft.title.as_str(), draft.machine.as_deref()), ("fix zoom", Some("birch")));
        // Being deleted: no button, no box.
        m.update(Action::ComposeEscape);
        let going = crate::hosts::HostId { provider: "lab".into(), id: "up".into() };
        (m.workers[0].host, m.hosts.deleting) = (Some(going.clone()), Some(going));
        let gone = m.workers[0].id;
        assert!(!m.takes_new_task(gone));
        m.update(Action::MachineNewTask { worker: gone });
        assert_eq!(m.compose_line(), None);
    }

    /// The Machine view's +: as a machine's New task…, and this Mac's takes a kept line back here.
    #[test]
    fn a_machine_groups_plus_picks_that_machine_or_this_mac() {
        let mut m = paired();
        let plus =
            |group: Option<&str>| Action::GroupNewTask { view: TasksView::Machine, group: group.map(Into::into) };
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.update(plus(Some("atlas")));
        let of = |m: &Model| m.compose_draft().map(|draft| (draft.title, draft.machine));
        assert_eq!(of(&m), Some(("fix zoom".into(), Some("atlas".into()))));
        m.update(plus(None));
        assert_eq!(of(&m), Some(("fix zoom".into(), None)));
        // A removed machine takes none: no +, no box.
        m.update(Action::ComposeEscape);
        let gone = "a removed machine";
        let takes = |group| m.group_takes_task(TasksView::Machine, group);
        assert_eq!((takes(None), takes(Some("atlas")), takes(Some(gone))), (true, true, false));
        m.update(plus(Some(gone)));
        assert_eq!(m.compose_line(), None);
    }

    /// A routine's draft runs on no machine: a machine's New task… keeps it, for a box of its own.
    #[test]
    fn a_machines_new_task_leaves_a_kept_routines_draft_for_later() {
        let mut m = paired();
        let set = Action::SetRoutines { dir: Some("/r".into()), listed: Vec::new(), broken: Vec::new() };
        m.update(set.sent_by(Origin::System));
        m.update(Action::RoutineNew);
        m.compose = Some(crate::model::Field::lines_of("every monday", 100));
        let line = m.compose_line().cloned().unwrap();
        assert!(m.compose_routine && !line.is_empty(), "{line}");
        m.put_compose_aside();
        m.update(Action::MachineNewTask { worker: WorkerId(9) });
        assert_eq!((m.compose_routine, m.compose_picked.machine.as_deref()), (false, Some("atlas")));
        // The task's own line put aside keeps the routine's under it.
        m.compose = Some(crate::model::Field::lines_of("tidy", 100));
        m.put_compose_aside();
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!((m.compose_line().map(String::as_str), m.compose_routine), (Some("tidy"), false));
        m.update(Action::ComposeEscape);
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!((m.compose_line(), m.compose_routine), (Some(&line), true));
    }

    /// Nor is a new app's lost under the task a group's + began.
    #[test]
    fn a_groups_plus_leaves_a_kept_apps_draft_for_later() {
        let mut m = paired();
        m.update(Action::SetApplets { on: true, listed: vec![] }.sent_by(Origin::System));
        m.update(Action::AppletNew);
        assert!(m.compose_applet);
        m.compose = Some(crate::model::Field::lines_of("a timer", 100));
        m.update(Action::GroupNewTask { view: TasksView::Machine, group: None });
        assert!(!m.compose_applet && m.compose_line().is_some_and(|line| line.is_empty()));
        m.compose = Some(crate::model::Field::lines_of("tidy", 100));
        m.put_compose_aside();
        m.update(Action::OpenCompose { text: String::new() });
        m.update(Action::ComposeEscape);
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!((m.compose_line().map(String::as_str), m.compose_applet), (Some("a timer"), true));
    }

    fn group_plus(view: TasksView, group: Option<&str>) -> Action {
        Action::GroupNewTask { view, group: group.map(Into::into) }
    }

    /// Notes that each link a repository: `alpha` app, `beta` web.
    fn linked(m: &mut Model) {
        use crate::note_front::{Front, NoteLink, To};
        m.repos = vec![repo("app"), repo("web"), repo("zed")];
        let project = |name: &str, folder: &str| crate::projects::Project {
            path: format!("/n/projects/{name}"),
            title: name.into(),
            note: None,
            modified: 1,
            front: Front {
                links: vec![NoteLink { text: folder.into(), place: To::Folder(folder.into()) }],
                ..Default::default()
            },
        };
        let listed = vec![project("alpha", "/code/app"), project("beta", "/code/web")];
        let set = Action::SetProjects { unread: false, on: true, listed, areas: vec![], ideas: None };
        m.update(set.sent_by(Origin::System));
    }

    /// The repository a group's + brought goes with the next group's; one the user picked stays.
    #[test]
    fn a_groups_plus_takes_the_last_groups_repository_away_not_the_users() {
        let plus = |group| group_plus(TasksView::Project, group);
        let mut m = Model::default();
        linked(&mut m);
        let of = |m: &Model| m.compose_draft().map(|draft| (draft.project, draft.repo)).unwrap();
        let is = |project: &str, repo: &str| (Some(project.to_string()), Some(repo.to_string()));
        m.update(plus(Some("alpha")));
        assert_eq!(of(&m), is("alpha", "app"));
        m.update(plus(Some("beta")));
        assert_eq!(of(&m), is("beta", "web"), "the box still open");
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("fix zoom".into()) });
        m.put_compose_aside();
        m.update(plus(Some("alpha")));
        assert_eq!(of(&m), is("alpha", "app"), "kept with words");
        m.update(plus(Some("zed")));
        m.update(plus(Some("beta")));
        assert_eq!(of(&m), is("beta", "web"), "a repository's group before");
        m.update(plus(None));
        m.update(plus(Some("alpha")));
        assert_eq!(of(&m), is("alpha", "app"), "no project before");
        m.update(Action::ComposePick { mark: '>', name: Some("zed".into()) });
        m.update(plus(Some("beta")));
        assert_eq!(of(&m), is("beta", "zed"), "the user's own pick");
        m.update(plus(Some("zed")));
        m.update(plus(Some("beta")));
        assert_eq!(of(&m), is("beta", "zed"), "still theirs, its group's + pressed too");
        // Typed, or picked by its path.
        for (text, path) in [("fix zoom >zed", None), ("fix zoom", Some("/code/zed"))] {
            (m.compose, m.compose_kept) = (None, None);
            m.update(Action::OpenCompose { text: text.into() });
            if let Some(path) = path {
                m.update(Action::ComposePick { mark: '>', name: Some(path.into()) });
            }
            m.update(plus(Some("zed")));
            m.update(plus(Some("beta")));
            assert_eq!(of(&m), is("beta", "zed"), "{text} {path:?}");
        }
    }

    /// Two groups but for an accented capital; and a folder taken in the repository a + brought is the user's.
    #[test]
    fn a_groups_plus_takes_its_own_spelling_and_leaves_a_folder_taken() {
        let plus = |group| group_plus(TasksView::Project, Some(group));
        let mut m = Model::default();
        linked(&mut m);
        for name in ["Équipe", "Équipe", "équipe"] {
            let id = m.file("a task".into(), 3, crate::tasks::State::Captured);
            m.tasks.tag(id, Some(name.into()), None);
        }
        m.update(plus("équipe"));
        assert_eq!(m.compose_draft().unwrap().project.as_deref(), Some("équipe"));
        m.update(plus("alpha"));
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("fix ./src/".into()) });
        let (typed, place) = ("./src/".into(), "/code/app/src".into());
        m.compose_folder = Some(super::super::Taken { typed, place, repo: Some("/code/app".into()) });
        assert_eq!(m.compose_folder(), Some("./src/"));
        m.update(plus("beta"));
        let project = m.compose_draft().unwrap().project;
        assert_eq!((m.compose_folder(), project.as_deref()), (Some("./src/"), Some("beta")));
        // Given up, its repository goes with the next +.
        m.compose_folder = None;
        m.update(plus("beta"));
        assert_eq!(m.compose_draft().unwrap().repo.as_deref(), Some("web"));
        // One taken in another repository does not hold it.
        let (typed, place) = ("./src/".into(), "/code/zed/src".into());
        m.compose_folder = Some(super::super::Taken { typed, place, repo: Some("/code/zed".into()) });
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert(" >zed ".into()) });
        assert_eq!(m.compose_folder(), Some("./src/"));
        m.update(plus("alpha"));
        assert_eq!(m.compose_picked.repo, None, "nor is beta's web left under it");
    }

    /// "This checkout" of the repository a + brought goes with it: the next one's is not the workspace's own.
    #[test]
    fn a_groups_plus_after_this_checkout_brings_its_own_repository() {
        let mut m = Model::default();
        linked(&mut m);
        m.repo_dirs.worktrees = Some("/wt".into());
        m.update(group_plus(TasksView::Project, Some("alpha")));
        m.compose_worktree = false;
        m.update(group_plus(TasksView::Project, Some("beta")));
        assert_eq!((m.compose_draft().unwrap().repo.as_deref(), m.compose_worktree), (Some("web"), true));
        // "This workspace", with no folder for worktrees, is no checkout of it.
        m.repo_dirs.worktrees = None;
        m.compose_worktree = false;
        m.update(group_plus(TasksView::Project, Some("alpha")));
        assert!(!m.compose_worktree);
        (m.repo_dirs.worktrees, m.compose_worktree) = (Some("/wt".into()), true);
        // Of one typed over it, it is the user's.
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("fix zoom >zed".into()) });
        m.compose_worktree = false;
        m.update(group_plus(TasksView::Project, Some("alpha")));
        assert_eq!((m.compose_draft().unwrap().repo.as_deref(), m.compose_worktree), (Some("zed"), false));
    }

    /// A folder taken by its whole path holds the repository it is in, as `./src/` does.
    #[test]
    fn a_groups_plus_leaves_a_folder_taken_by_its_whole_path_in_its_repository() {
        let mut m = Model::default();
        linked(&mut m);
        m.update(group_plus(TasksView::Project, Some("alpha")));
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("fix /code/app/src/".into()) });
        let (typed, place) = ("/code/app/src/".into(), "/code/app/src".into());
        m.compose_folder = Some(super::super::Taken { typed, place, repo: None });
        assert!(m.compose_folder().is_some());
        m.update(group_plus(TasksView::Project, Some("beta")));
        assert_eq!(m.compose_draft().unwrap().repo.as_deref(), Some("app"));
    }

    /// Typed over what a group's + brought, a repository is the user's; a machine's one folder never is.
    #[test]
    fn a_groups_plus_knows_the_users_repository_from_a_groups_and_a_machines() {
        let plus = |group| group_plus(TasksView::Project, Some(group));
        let repo = |m: &Model| m.compose_draft().unwrap().repo;
        let mut m = paired();
        linked(&mut m);
        m.update(plus("alpha"));
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("fix zoom >zed".into()) });
        m.update(plus("zed"));
        m.update(plus("beta"));
        assert_eq!(repo(&m).as_deref(), Some("zed"));
        (m.compose, m.compose_kept) = (None, None);
        m.update(Action::OpenCompose { text: "fix zoom %atlas".into() });
        assert_eq!(repo(&m).as_deref(), Some("app"), "atlas's one folder");
        m.update(plus("app"));
        m.update(Action::ComposePick { mark: '%', name: None });
        m.update(plus("beta"));
        assert_eq!(repo(&m).as_deref(), Some("web"));
    }

    /// No project: nor the one folder a kept machine would give it, which is a group's.
    #[test]
    fn the_no_project_plus_leaves_a_machine_that_has_one_folder() {
        let mut m = paired();
        m.repos.push(repo("app"));
        m.update(Action::OpenCompose { text: "fix zoom %atlas".into() });
        assert_eq!(m.compose_draft().unwrap().repo.as_deref(), Some("app"));
        m.update(group_plus(TasksView::Project, None));
        let draft = m.compose_draft().unwrap();
        assert_eq!((draft.title.as_str(), draft.machine, draft.repo), ("fix zoom", None, None));
        // A folder of no repository listed here is in no group: the machine stays.
        m.repos.clear();
        m.update(Action::ComposePick { mark: '%', name: Some("atlas".into()) });
        m.update(group_plus(TasksView::Project, None));
        assert_eq!(m.compose_draft().unwrap().machine.as_deref(), Some("atlas"));
    }

    /// A path read in the last group's repository is not this one's.
    #[test]
    fn a_groups_plus_reads_the_lines_paths_again() {
        let mut m = Model::default();
        linked(&mut m);
        m.update(group_plus(TasksView::Project, Some("app")));
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("fix ./README.md".into()) });
        m.known_line = Some("fix ./README.md".into());
        let id = m.file("a task".into(), 3, crate::tasks::State::Captured);
        m.tasks.tag(id, Some("gamma".into()), None);
        m.update(group_plus(TasksView::Project, Some("gamma")));
        assert_eq!(m.known_line, None);
        // Another group of the same repository: as read, for the shell does not read it again.
        m.update(group_plus(TasksView::Project, Some("app")));
        m.known_line = Some("fix ./README.md".into());
        m.update(group_plus(TasksView::Project, Some("alpha")));
        assert_eq!((m.compose_repo().as_deref(), m.known_line.is_some()), (Some("/code/app"), true));
    }

    /// A pick the machine refuses takes no tag off: the repository's + comes to this Mac for it.
    #[test]
    fn a_repositorys_plus_again_wins_over_a_folder_typed_for_a_machine() {
        let mut m = paired();
        m.repos.push(repo("only-here"));
        let plus = Action::RepoNewTask { path: "/code/only-here".into(), axis: None };
        m.update(plus.clone());
        m.update(Action::FieldEdit { edit: crate::edit::Edit::Insert("fix zoom %atlas >app".into()) });
        assert!(!m.pick_over('>', Some("only-here".into())));
        assert_eq!(m.compose_line().map(String::as_str), Some("fix zoom %atlas >app"), "refused: as it was");
        m.update(plus);
        let draft = m.compose_draft().unwrap();
        let of = (draft.title.as_str(), draft.machine.as_deref(), draft.repo.as_deref());
        assert_eq!(of, ("fix zoom", None, Some("only-here")));
    }

    /// A new app with a name and no words yet, over a task's kept line: neither is lost, the last one first.
    #[test]
    fn a_groups_plus_keeps_a_named_app_and_the_task_put_aside() {
        let mut m = paired();
        m.update(Action::SetApplets { on: true, listed: vec![] }.sent_by(Origin::System));
        m.update(Action::OpenCompose { text: "fix zoom".into() });
        m.put_compose_aside();
        m.update(Action::AppletNew);
        m.compose_name = "Tea".into();
        m.update(group_plus(TasksView::Machine, None));
        assert!(!m.compose_applet);
        let mut kept = Vec::new();
        m.update(Action::ComposeEscape);
        while m.compose_kept.is_some() {
            m.update(Action::OpenCompose { text: String::new() });
            kept.push((m.compose_line().cloned().unwrap(), m.compose_applet, m.compose_name.to_string()));
            m.compose = None;
        }
        assert_eq!(kept, [(String::new(), true, "Tea".into()), ("fix zoom".into(), false, String::new())]);
    }

    /// Projects' + opens a task's box too: an app's draft kept is not made the project's.
    #[test]
    fn a_projects_plus_leaves_a_kept_apps_draft_for_later() {
        let mut m = Model::default();
        linked(&mut m);
        m.update(Action::SetApplets { on: true, listed: vec![] }.sent_by(Origin::System));
        m.update(Action::AppletNew);
        m.compose = Some(crate::model::Field::lines_of("a timer", 100));
        m.put_compose_aside();
        m.update(Action::ProjectNewTask { path: "/n/projects/alpha".into() });
        let draft = m.compose_draft().unwrap();
        assert_eq!(
            (m.compose_applet, draft.project.as_deref(), draft.repo.as_deref()),
            (false, Some("alpha"), Some("app"))
        );
        m.update(Action::ComposeEscape);
        m.compose = None;
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!((m.compose_line().map(String::as_str), m.compose_applet), (Some("a timer"), true));
    }

    /// A repository's + in an open box: its task is there, whatever the draft was for.
    #[test]
    fn a_repositorys_plus_wins_over_the_drafts_kind_folder_and_machine() {
        let plus = || Action::RepoNewTask { path: "/code/only-here".into(), axis: None };
        let mut m = paired();
        m.repos.push(repo("only-here"));
        let dir = |m: &Model| m.compose_plan().and_then(|plan| plan.dir);
        // An app's draft: put aside, a task's box opened.
        m.update(Action::OpenCompose { text: "a clock".into() });
        m.compose_applet = true;
        m.update(plus());
        assert_eq!((m.compose_applet, m.compose_line().map(String::as_str)), (false, Some("")));
        assert_eq!(dir(&m).as_deref(), Some("only-here"));
        m.update(Action::ComposeEscape);
        // A machine that does not share it: this Mac.
        m.compose_kept = None;
        m.update(Action::OpenCompose { text: "fix zoom %atlas >app".into() });
        assert!(m.box_sends());
        m.update(plus());
        let draft = m.compose_draft().unwrap();
        assert_eq!((draft.title.as_str(), draft.machine.as_deref()), ("fix zoom", None));
        assert_eq!(dir(&m).as_deref(), Some("only-here"));
        // A folder taken from the dropdown: its path stays as text.
        m.update(Action::ComposeEscape);
        (m.compose, m.compose_kept) = (None, None);
        m.update(Action::OpenCompose { text: "plan ~/x/".into() });
        m.compose_folder = Some(super::super::Taken { typed: "~/x/".into(), place: "/x".into(), repo: None });
        assert_eq!(dir(&m).as_deref(), Some("~/x/"));
        m.update(plus());
        assert_eq!((m.compose_line().unwrap().as_str(), dir(&m).as_deref()), ("plan ~/x/", Some("only-here")));
    }
}
