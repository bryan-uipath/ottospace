//! The model's side of agent mode (`crate::agent_mode`): each app pane's grant, the user's level
//! and menu, and who may read a pane. Who may send each action is `Model::refusal`.

use super::{Action, Effect, Kind, Model, PaneId, STALE_PASS};
use crate::agent_mode::{self, AppUse, Grant, Level, Menu, PaneView, TabView, Turn, WorkspaceView};
use crate::features::Feature;
use crate::tasks::{Caller, TaskId};
use crate::transcript::Notice;

/// Whether a record of `kind` keeps the level the user picked: an app's window, a terminal.
fn keeps_level(kind: &crate::marks::RecordKind) -> bool {
    use crate::marks::RecordKind;
    matches!(kind, RecordKind::App { .. } | RecordKind::Terminal)
}

impl Model {
    /// After every step: every app pane has a grant, for every task. Its level is the one the
    /// user picked for it (on the robot, or kept from a run before once the same app's window
    /// fills it), else the default. A closed or emptied pane forgets it. A terminal's default is See,
    /// or See and act for one a task's agent opened.
    pub(super) fn settle_agent(&mut self) {
        let apps: Vec<PaneId> = self
            .tab_panes()
            .into_iter()
            .flatten()
            .filter(|id| self.pane(*id).is_some_and(|pane| agent_mode::grantable(&pane.kind)))
            .collect();
        // A restored pane's level, once its window is there: only a window of the same app.
        for pane in &apps {
            if let Some(waiting) = self.agent.restored.remove(pane).filter(|waiting| self.same_app(*pane, waiting)) {
                self.agent.chosen.insert(*pane, waiting.level);
            }
        }
        // A pick on a slot whose window went waits for the next one, as a restored pane's does.
        let chosen: Vec<(PaneId, Level)> = self.agent.chosen.iter().map(|(pane, level)| (*pane, *level)).collect();
        for (pane, level) in chosen {
            if let Some(Kind::Slot { name, bundle }) = self.pane(pane).map(|pane| &pane.kind) {
                let waiting = agent_mode::Waiting { level, bundle: bundle.clone(), name: name.clone() };
                self.agent.restored.insert(pane, waiting);
            }
        }
        // A kept level waits only while its pane does: empty or a slot, for its window.
        let restored = std::mem::take(&mut self.agent.restored);
        self.agent.restored = restored.into_iter().filter(|(pane, _)| self.waits_for_window(*pane)).collect();
        self.agent.chosen.retain(|pane, _| apps.contains(pane));
        self.agent.last.retain(|pane, _| apps.contains(pane));
        self.agent.opened.retain(|pane, _| apps.contains(pane));
        let terminals = std::mem::take(&mut self.agent.terminals);
        self.agent.terminals = terminals.into_iter().filter(|(pane, _)| self.is_terminal(*pane)).collect();
        self.agent.landed.retain(|pane, _| apps.contains(pane));
        let made = std::mem::take(&mut self.agent.made);
        self.agent.made = made.into_iter().filter(|(pane, _)| self.pane(*pane).is_some()).collect();
        // Never above its profile's `agents` (a web pane's): the user's cap on what its logins do.
        let level = |pane: &PaneId| {
            if self.is_terminal(*pane) {
                // Its opener's own: `terminal_level` says another task's.
                return self.terminal_level(
                    *pane,
                    self.agent.terminals.get(pane).map_or(Caller::Unknown, |by| Caller::Task(*by)),
                );
            }
            let level = self.agent.chosen.get(pane).copied().unwrap_or(self.agent.default);
            level.min(self.profile_of(*pane).map_or(Level::Act, |name| self.profile_rule(&name).0))
        };
        self.agent.panes = apps.iter().map(|pane| (*pane, Grant { level: level(pane) })).collect();
        if self.agent.menu.is_some_and(|menu| !self.agent.panes.contains_key(&menu.pane)) {
            self.agent.menu = None;
        }
    }

    fn is_terminal(&self, pane: PaneId) -> bool {
        self.pane(pane).is_some_and(|pane| pane.kind == Kind::Terminal)
    }

    /// After every step: a use that is over (its turn ended, too long ago, Off) goes; the shell hides
    /// a page off show no other task uses.
    pub(super) fn settle_page_uses(&mut self, effects: &mut Vec<Effect>) {
        let ended: Vec<(PaneId, TaskId)> = (self.agent.using.iter())
            .filter(|((pane, task), last)| {
                !self.usable_page(*pane) || self.use_ends(*task, last).is_none_or(|at| at <= self.now)
            })
            .map(|(of, _)| *of)
            .collect();
        for of in ended {
            self.agent.using.remove(&of);
            effects.push(Effect::WebPaints { pane: of.0 });
        }
    }

    /// `pane` is a web page a task may see.
    fn usable_page(&self, pane: PaneId) -> bool {
        self.agent.level(pane) >= Level::See
            && matches!(self.pane(pane).map(|pane| &pane.kind), Some(Kind::Web { .. }))
            && !self.shows_no_web_page(pane)
    }

    /// When `task`'s use ends if it uses the page no more; none once its turn, and the background tasks
    /// it left, are over. A queued message's turn is another.
    fn use_ends(&self, task: TaskId, last: &agent_mode::PageUse) -> Option<u64> {
        let Some(turn) = last.turn else { return Some(last.at.saturating_add(agent_mode::LIVE_MS)) };
        let t = &self.chat(&crate::talk::Subject::Task(task))?.transcript;
        let runs = t.live && t.turn.as_ref().map_or(t.waits_on_subtasks(), |now| now.from == turn);
        runs.then(|| last.at.saturating_add(agent_mode::LIVE_TURN_MS))
    }

    /// The soonest a page's use ends.
    pub(super) fn page_use_ends(&self) -> Option<u64> {
        self.agent.using.iter().filter_map(|((_, task), last)| self.use_ends(*task, last)).min()
    }

    /// `task`'s agent starts to use `pane`'s page: live before the use reaches it, as a hidden one takes
    /// no input and paints nothing.
    fn page_used(&mut self, task: TaskId, pane: PaneId, at: u64, effects: &mut Vec<Effect>) {
        if self.by_user || !self.usable_page(pane) {
            return;
        }
        let chat = self.chat(&crate::talk::Subject::Task(task)).filter(|chat| chat.transcript.live);
        let turn = chat.and_then(|chat| chat.transcript.turn.as_ref()).map(|turn| turn.from);
        self.agent.using.insert((pane, task), agent_mode::PageUse { at, turn });
        effects.push(Effect::WebPaints { pane });
    }

    /// Whether web pane `pane` is drawn, or recorded as if it were.
    pub fn web_drawn(&self, pane: PaneId) -> bool {
        self.seen(pane) || self.recordings.contains_key(&pane)
    }

    /// Whether web pane `pane`'s page is live (Chromium paints it, it takes input): drawn, or in use
    /// by a task.
    pub fn web_paints(&self, pane: PaneId) -> bool {
        self.web_drawn(pane) || self.agent.using.keys().any(|(used, _)| *used == pane)
    }

    /// The pages tasks use off show, for the status bar: each pane and its tasks, the last used first.
    pub fn pages_behind(&self) -> Vec<(PaneId, Vec<TaskId>)> {
        let mut uses: Vec<_> = self.agent.using.iter().filter(|((pane, _), _)| !self.on_show(*pane)).collect();
        uses.sort_by_key(|(_, last)| std::cmp::Reverse(last.at));
        let mut behind: Vec<(PaneId, Vec<TaskId>)> = Vec::new();
        for ((pane, task), _) in uses {
            match behind.iter_mut().find(|(of, _)| of == pane) {
                Some((_, tasks)) => tasks.push(*task),
                None => behind.push((*pane, vec![*task])),
            }
        }
        behind
    }

    /// A web pane's profile, by name (`default` for none picked); none for another pane.
    pub fn profile_of(&self, pane: PaneId) -> Option<String> {
        match &self.pane(pane)?.kind {
            Kind::Web { profile, .. } => Some(profile.clone().unwrap_or_else(|| agent_mode::DEFAULT_PROFILE.into())),
            _ => None,
        }
    }

    /// A profile's `agents`, `devtools` and `reach`, as the settings say or by default.
    pub fn profile_rule(&self, name: &str) -> (Level, agent_mode::Devtools, agent_mode::WebReach) {
        agent_mode::profile_rule(&self.agent.profiles, self.agent.profiles_unread, name)
    }

    /// Where a task may send a page of profile `name` (`web_go`, `web_open`): its `reach`, at most
    /// `public` with `web_go_loopback: false` (the older switch).
    pub fn web_reach(&self, name: &str) -> agent_mode::WebReach {
        let cap = if self.agent.public_only { agent_mode::WebReach::Public } else { agent_mode::WebReach::Network };
        self.profile_rule(name).2.min(cap)
    }

    /// The reach each step of `pane`'s page is checked against (`ax_web::hop`) while a task holds it
    /// (a grant, or its own `web_open`): its profile's. None: the user's alone, never checked.
    pub fn web_guard(&self, pane: PaneId) -> Option<agent_mode::WebReach> {
        let held = self.agent.level(pane) != Level::Off || self.agent.opened.contains_key(&pane);
        let web = matches!(self.pane(pane).map(|pane| &pane.kind), Some(Kind::Web { .. }));
        (held && web).then(|| self.web_reach(self.profile_of(pane).as_deref().unwrap_or(agent_mode::DEFAULT_PROFILE)))
    }

    /// Whether a task may run script in `pane`'s page at `url` (its address, or its document's own
    /// origin): See and act, the flag, and its profile's `devtools` there. The shell asks before the
    /// script is sent and again before its result is given.
    pub fn develops(&self, pane: PaneId, url: &str) -> Result<(), String> {
        if !self.features.on(Feature::WebDevtools) {
            return Err(Feature::WebDevtools.off().into());
        }
        if self.agent.level(pane) < Level::Act {
            return Err("agent mode is no longer See and act on this pane".into());
        }
        let profile = self.profile_of(pane).unwrap_or_else(|| agent_mode::DEFAULT_PROFILE.into());
        Ok(crate::ax_web::develops(url, self.profile_rule(&profile).1)?)
    }

    /// `develops` at `pane`'s page's address.
    pub fn develops_now(&self, pane: PaneId) -> Result<(), String> {
        let url = match self.pane(pane).map(|pane| &pane.kind) {
            Some(Kind::Web { url, .. }) => url.as_str(),
            _ => "",
        };
        self.develops(pane, url)
    }

    /// Where `pane`'s page's request bodies are kept (`Net::develop`): its profile's `devtools`, each
    /// document's address held to it; none below See and act.
    pub fn web_bodies(&self, pane: PaneId) -> Option<agent_mode::Devtools> {
        let profile = self.profile_of(pane).unwrap_or_else(|| agent_mode::DEFAULT_PROFILE.into());
        let devtools = self.profile_rule(&profile).1;
        let kept =
            self.web_records(pane) && self.agent.level(pane) >= Level::Act && devtools != agent_mode::Devtools::Off;
        kept.then_some(devtools)
    }

    /// Whether `pane`'s page's requests are recorded (`web_network`): a web page with the
    /// `web_devtools` flag, granted above Off (a `web_open` pane the user set Off is not), showing
    /// no file the user opened (`FILES_USERS`).
    pub fn web_records(&self, pane: PaneId) -> bool {
        self.features.on(Feature::WebDevtools) && self.usable_page(pane)
    }

    /// The profiles agents may use (`workspace`): `default`, those listed and those of open web
    /// panes; none at `off`, whose name is the user's alone.
    fn profile_views(&self) -> Vec<agent_mode::ProfileView> {
        let mut names: std::collections::BTreeSet<String> = self.agent.profiles.keys().cloned().collect();
        names.insert(agent_mode::DEFAULT_PROFILE.into());
        names.extend(self.panes.iter().filter_map(|pane| self.profile_of(pane.id)));
        let views = names.into_iter().map(|name| {
            let (agents, devtools, _) = self.profile_rule(&name);
            // The reach that holds: `web_go_loopback: false` caps it.
            let reach = self.web_reach(&name);
            let about = self.agent.profiles.get(&name).and_then(|rule| rule.about.clone());
            agent_mode::ProfileView { name, agents, devtools, reach, about }
        });
        views.filter(|view| view.agents > Level::Off).collect()
    }

    /// Whether `pane` waits for a window: empty, or a slot.
    fn waits_for_window(&self, pane: PaneId) -> bool {
        self.pane(pane).is_some_and(|pane| matches!(pane.kind, Kind::Empty | Kind::Slot { .. }))
    }

    /// Whether `pane` holds a window of the app a restored record waited for.
    fn same_app(&self, pane: PaneId, waiting: &agent_mode::Waiting) -> bool {
        match self.pane(pane).map(|pane| &pane.kind) {
            Some(Kind::App { bundle, name, .. }) => {
                crate::marks::same_app((bundle.as_deref(), name), (waiting.bundle.as_deref(), &waiting.name))
            }
            _ => false,
        }
    }

    /// The level the user picked for each app pane and terminal of `record`, on its pane
    /// (`agent_mode::KEY`); no other. Read back (a restart, a tab mark) an app's waits for its window
    /// (`wait_for_kept`).
    pub(crate) fn keep_levels(&self, record: &mut crate::marks::TabRecord) {
        for pane in &mut record.panes {
            pane.extra.remove(agent_mode::KEY);
            let kept = self.agent.kept(pane.id).filter(|_| keeps_level(&pane.kind));
            // A terminal still waiting for its folder: the level its record keeps.
            let waiting = self.marks.unfilled().iter().find(|empty| empty.pane == pane.id);
            let waiting =
                waiting.and_then(|empty| empty.record.extra.get(agent_mode::KEY)).filter(|_| keeps_level(&pane.kind));
            if let Some(kept) = kept.and_then(|kept| serde_json::to_value(kept).ok()).or_else(|| waiting.cloned()) {
                pane.extra.insert(agent_mode::KEY.into(), kept);
            }
        }
    }

    /// A tab mark of `pane`'s tab keeps the level the user has picked for it now, on the record
    /// `pane` is (`Mark::panes`, a swap since too), while it records the same app.
    fn mark_level(&mut self, pane: PaneId) {
        let Some(tab) = self.tab_of(pane) else { return };
        let Some(live) = self.pane(pane).map(|open| open.kind.clone()) else { return };
        let kept = self.agent.kept(pane).and_then(|kept| serde_json::to_value(kept).ok());
        for (panes, record) in self.marks.tab_records(tab) {
            let Some(id) = panes.iter().find(|(_, now)| *now == pane).map(|(id, _)| *id) else { continue };
            let Some(kept_pane) = record.panes.iter_mut().find(|recorded| recorded.id == id) else { continue };
            if keeps_level(&kept_pane.kind) && kept_pane.kind.is(&live) {
                match &kept {
                    Some(kept) => drop(kept_pane.extra.insert(agent_mode::KEY.into(), kept.clone())),
                    None => drop(kept_pane.extra.remove(agent_mode::KEY)),
                }
            }
        }
    }

    /// `pane`, a terminal from `record`: at the level the user picked for it, if one is kept.
    pub(crate) fn terminal_kept(&mut self, pane: PaneId, record: &crate::marks::PaneRecord) {
        if let Some(level) = record.kept_level().filter(|_| self.is_terminal(pane)) {
            self.agent.chosen.insert(pane, level);
        }
    }

    /// Each pane rebuilt from its record: an empty or slot pane whose record keeps a level waits
    /// for its window, to take it (`settle_agent`). Any free window of an app may fill any empty
    /// pane waiting for it (a title is only a hint, `pick_window`), so those all take the strictest
    /// level among them, earlier waits too; a slot's own selector picks its window (#820).
    pub(crate) fn wait_for_kept(&mut self, rebuilt: &[(PaneId, &crate::marks::PaneRecord)]) {
        // A terminal is there already: its level is its own again at once.
        for (pane, kept) in rebuilt {
            self.terminal_kept(*pane, kept);
        }
        let slot = |model: &Model, pane: PaneId| matches!(model.pane(pane).map(|p| &p.kind), Some(Kind::Slot { .. }));
        // (pane, its wait at its own level, picked by the user).
        let mut waits: Vec<(PaneId, agent_mode::Waiting, bool)> = (rebuilt.iter())
            .filter(|(pane, _)| self.waits_for_window(*pane))
            .filter_map(|(pane, kept)| {
                let crate::marks::RecordKind::App { bundle, name, .. } = &kept.kind else { return None };
                let picked = kept.kept_level();
                let level = picked.unwrap_or(self.agent.default);
                Some((
                    *pane,
                    agent_mode::Waiting { level, bundle: bundle.clone(), name: name.clone() },
                    picked.is_some(),
                ))
            })
            .collect();
        let earlier = self.agent.restored.iter().filter(|(pane, _)| !slot(self, **pane));
        waits.extend(earlier.map(|(pane, waiting)| (*pane, waiting.clone(), true)).collect::<Vec<_>>());
        for (pane, waiting, picked) in &waits {
            if slot(self, *pane) {
                if *picked {
                    self.agent.restored.insert(*pane, waiting.clone());
                }
                continue;
            }
            let app = (waiting.bundle.as_deref(), waiting.name.as_str());
            let alike = |(other, w, _): &&(PaneId, agent_mode::Waiting, bool)| {
                !slot(self, *other) && crate::marks::same_app(app, (w.bundle.as_deref(), &w.name))
            };
            let level = waits.iter().filter(alike).map(|(_, w, _)| w.level).min().unwrap_or(waiting.level);
            // An unpicked pane waits only if another's pick could land on it.
            if *picked || waits.iter().filter(alike).any(|(other, _, picked)| other != pane && *picked) {
                self.agent.restored.insert(*pane, agent_mode::Waiting { level, ..waiting.clone() });
            }
        }
    }

    /// Who may use `pane` for `caller`, and as which task: any task's live pass, the pane an app
    /// pane at See or more; too soon after the last use of its kind, refused (a read or a look waits:
    /// `app_turn`). The shell asks before it serves and again before it delivers (Off since: dropped).
    pub fn app_access(&self, pane: PaneId, caller: Caller, what: AppUse, now: u64) -> Result<TaskId, String> {
        let task = self.app_may(pane, caller, what)?;
        let last = self.agent.last.get(&pane).and_then(|uses| uses.get(&what));
        if last.is_some_and(|at| now.saturating_sub(*at) < what.every_ms()) {
            let when = if what.acts() { "a moment" } else { "less than a second" };
            return Err(format!("pane {pane} was {} {when} ago: try again in a moment", what.verb()));
        }
        Ok(task)
    }

    /// As `app_access`, for a read or a look: too soon, it waits instead of being refused. `ahead`: how
    /// many of its kind wait for this pane before it, each a turn; past `LINE_MOST`, refused. The shell
    /// asks again after the wait (Off since: refused).
    pub fn app_turn(&self, pane: PaneId, caller: Caller, what: AppUse, ahead: usize, now: u64) -> Result<Turn, String> {
        let task = self.app_may(pane, caller, what)?;
        if ahead >= agent_mode::LINE_MOST {
            return Err(format!("{ahead} requests already wait for pane {pane}: try again once they are answered"));
        }
        let last = self.agent.last.get(&pane).and_then(|uses| uses.get(&what));
        // A last use after now: the clock was set back, which nobody waits out.
        let since = last.and_then(|at| now.checked_sub(*at)).unwrap_or(u64::MAX);
        let left = what.every_ms().saturating_sub(since) + ahead as u64 * what.every_ms();
        Ok(if left == 0 { Turn::Now(task) } else { Turn::Wait(left) })
    }

    /// As `app_access`, for a list of steps (`web_steps`), which paces itself: each step as its
    /// single tool is allowed, all of them before the first runs.
    pub fn steps_access(
        &self,
        pane: PaneId,
        caller: Caller,
        steps: &[crate::web_steps::Step],
    ) -> Result<TaskId, String> {
        // A page's, behind the flag: as a wait.
        let task = self.app_may(pane, caller, AppUse::Wait)?;
        crate::web_steps::check(steps)?;
        steps.iter().try_for_each(|step| self.app_may(pane, caller, step.used()).map(drop))?;
        Ok(task)
    }

    /// How many times the user stopped `task`'s agent: more than when a list of steps began, it ends.
    /// Not its turn's end: a sub-agent it left at work may run one past it.
    pub fn stops(&self, task: TaskId) -> u64 {
        self.agent.stops.get(&task).copied().unwrap_or_default()
    }

    /// After every step: each agent told to stop is counted at once, before its runner says it did.
    pub(super) fn count_stops(&mut self, effects: &[Effect]) {
        for effect in effects {
            if let Effect::AgentInterrupt { task: crate::talk::Subject::Task(task) } = effect {
                *self.agent.stops.entry(*task).or_default() += 1;
            }
        }
    }

    /// `app_access`'s rules but the time between two uses.
    pub fn app_may(&self, pane: PaneId, caller: Caller, what: AppUse) -> Result<TaskId, String> {
        let task = match caller {
            Caller::Anyone => return Err(agent_mode::NO_PASS.into()),
            Caller::Unknown => return Err(STALE_PASS.into()),
            Caller::Task(task) => task,
        };
        let Some(grant) = self.agent.panes.get(&pane).filter(|_| !self.is_terminal(pane)) else {
            return Err(format!("pane {pane} is not an app or web pane"));
        };
        self.apart(pane, caller)?;
        if grant.level < Level::See {
            return Err(off_at(pane));
        }
        if matches!(what, AppUse::Console | AppUse::Wait | AppUse::Network | AppUse::Eval)
            && !self.features.on(Feature::WebDevtools)
        {
            return Err(Feature::WebDevtools.off().into());
        }
        // A wait reads a page's tree until a node shows: an app's window is read once, by `app_read`.
        if what == AppUse::Wait && !matches!(self.pane(pane).map(|pane| &pane.kind), Some(Kind::Web { .. })) {
            return Err(agent_mode::WAITS_ON_PAGES.into());
        }
        if what.needs_act() && grant.level < Level::Act {
            return Err(format!("pane {pane} is at See: {}", agent_mode::SEE_ONLY));
        }
        let web = matches!(self.pane(pane).map(|pane| &pane.kind), Some(Kind::Web { .. }));
        match () {
            _ if what.on_app() && web => return Err(agent_mode::NOT_AN_APP.into()),
            _ if what.needs_act() && !what.on_app() && !web => return Err(agent_mode::NOT_A_PAGE.into()),
            _ => {}
        }
        // Nothing presses under the user's hands: not while they type in it, nor while their sneak labels it.
        if what.on_app() && self.live == Some(pane) {
            return Err(format!("the user is in pane {pane}: try again once they leave it"));
        }
        if what.on_app() && self.sneak.as_ref().and_then(|sneak| sneak.app).is_some_and(|app| app.pane == pane) {
            return Err(format!("the user's sneak labels are on pane {pane}: try again in a moment"));
        }
        // Going elsewhere leaves the page (`web_go`: a web address alone).
        if what != AppUse::Go && self.shows_no_web_page(pane) {
            return Err(format!("pane {pane} {}", super::web::FILES_USERS));
        }
        // Develop: the profile's `devtools` for the page's address (the shell asks again at the page's own).
        if what == AppUse::Eval {
            self.develops_now(pane)?;
        }
        Ok(task)
    }

    /// `pane` is at See or more (`app_look`, a recording of a page); else why not.
    pub(super) fn sees(&self, pane: PaneId) -> Result<(), String> {
        (self.agent.level(pane) >= Level::See).then_some(()).ok_or_else(|| off_at(pane))
    }

    /// What `caller` may do in terminal `pane`: the user's pick, for every client. With none, a task's
    /// agent at See, or at See and act in one it opened; a client with no pass anything, as ever. One on a
    /// machine: nothing, as its desktop.
    pub fn terminal_level(&self, pane: PaneId, caller: Caller) -> Level {
        match (self.agent.chosen.get(&pane), caller) {
            (Some(level), _) => *level,
            (None, _) if self.shell_host(pane).is_some() => Level::Off,
            (None, Caller::Anyone) => Level::Act,
            (None, Caller::Task(task)) if self.agent.terminals.get(&pane) == Some(&task) => Level::Act,
            (None, _) => Level::See,
        }
    }

    /// Whether `caller` may read `pane`'s text (`capture`, `wait`, a picture, a recording, the state):
    /// `pane_access`, and a terminal at See or more, never the user's sign-in on a machine.
    pub fn pane_reads(&self, pane: PaneId, caller: Caller) -> Result<(), String> {
        self.pane_access(pane, caller)?;
        // What it says is a code the user then approves on GitHub: no client reads it, or puts one there.
        if self.hosts.signing.as_ref().is_some_and(|s| s.pane == pane) {
            return Err(format!("pane {pane} is a sign-in: the user's alone"));
        }
        let off = self.is_terminal(pane) && self.terminal_level(pane, caller) < Level::See;
        if off { Err(off_at(pane)) } else { Ok(()) }
    }

    /// Whether `caller` may type into `pane` or close it (`type`, `terminal_type`, `key`, `close`):
    /// `pane_access`, and a terminal at See and act.
    pub fn pane_types(&self, pane: PaneId, caller: Caller) -> Result<(), String> {
        self.pane_reads(pane, caller)?;
        let act = !self.is_terminal(pane) || self.terminal_level(pane, caller) == Level::Act;
        act.then_some(()).ok_or_else(|| format!("pane {pane} is at See: {}", agent_mode::TERMINAL_SEE_ONLY))
    }

    /// Whether `caller` may press a key now: `key_access`, and `pane_types` where it would land.
    pub fn key_types(&self, caller: Caller) -> Result<(), String> {
        self.key_access(caller)?;
        self.focused.map_or(Ok(()), |pane| self.pane_types(pane, caller))
    }

    /// Whether `caller` may choose the control `id` by its sneak label: a × only of what it may close.
    pub fn control_access(&self, id: &str, caller: Caller) -> Result<(), String> {
        let Some((kind, Ok(of))) = id.split_once(':').map(|(kind, of)| (kind, of.parse::<u32>())) else {
            return Ok(());
        };
        match kind {
            "close" | "pane-tab-close" => self.pane_types(of, caller),
            "tab-close" => match self.tabs.iter().position(|tab| tab.id == of) {
                Some(index) => self.tab_closes(Some(index), caller),
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }

    /// Whether `caller` reaches pane `pane` at all (to move it, open beside it): a
    /// task's agent (its pass) only a pane of its own workspace, never another task's or the user's
    /// elsewhere; a made-up or dead pass nothing. With no pass, any same-user client may. A guard against
    /// slips, no boundary: an agent can drop its pass.
    pub fn pane_access(&self, pane: PaneId, caller: Caller) -> Result<(), String> {
        match caller {
            Caller::Anyone => Ok(()),
            Caller::Unknown => Err(STALE_PASS.into()),
            Caller::Task(task) => {
                let space = self.tab_of(pane).and_then(|id| self.tabs.iter().find(|tab| tab.id == id));
                let own = space.is_some_and(|tab| tab.space == self.task_space(task));
                self.apart(pane, caller)?;
                own.then_some(()).ok_or_else(|| {
                    format!("pane {pane} is not in task {task}'s workspace: a task's agent reaches only its own panes")
                })
            }
        }
    }

    /// The task whose agent asks for a terminal of its own; no one else has one.
    pub fn terminal_caller(caller: Caller) -> Result<TaskId, String> {
        match caller {
            Caller::Task(task) => Ok(task),
            Caller::Unknown => Err(STALE_PASS.into()),
            Caller::Anyone => Err(agent_mode::NO_PASS_TERMINAL.into()),
        }
    }

    /// Whether task `task`'s agent may open a pane (`open_app`, `terminal_open`): not the first of its
    /// workspace while the user is there and nothing else has their keys, which it would take.
    pub fn pane_open_check(&self, task: TaskId) -> Result<(), String> {
        let takes = self.focused.is_none() && self.keys_to_pane() && *self.space() == self.task_space(task);
        (!takes).then_some(()).ok_or_else(|| agent_mode::TAKES_KEYS.into())
    }

    /// Whether task `task`'s agent may open one more terminal (`terminal_open`), by `pane_open_check` too.
    pub fn terminal_open_check(&self, task: TaskId) -> Result<(), String> {
        self.pane_open_check(task)?;
        let most = agent_mode::TERMINALS_MOST;
        let open = self.agent.terminals.values().filter(|by| **by == task).count();
        (open < most).then_some(()).ok_or_else(|| {
            format!(
                "your task has {most} terminals open by terminal_open: use one of them, or ask the user to close one"
            )
        })
    }

    /// `TerminalOpen`: a terminal in the task's workspace, as `web_open`'s page: the keyboard stays.
    pub(crate) fn terminal_open(&mut self, task: TaskId, effects: &mut Vec<Effect>) {
        // The user splits with their own keys: this is an agent's.
        if !self.by_user
            && self.terminal_open_check(task).is_ok()
            && let Some(id) = self.open_beside_talk(task, Kind::Terminal, crate::layout::Axis::Right, effects)
        {
            self.agent.terminals.insert(id, task);
            // Where the task works, not its workspace's default: another task's may be that.
            let dir = self.task_worktree(task).map(str::to_string);
            let dir = dir.or_else(|| self.tasks.get(task).and_then(|task| task.dir().cloned()));
            if let Some(pane) = self.panes.iter_mut().find(|pane| pane.id == id) {
                pane.cwd = dir;
            }
        }
    }

    /// `AppHost`: an app's window in the task's workspace, as `web_open`'s page: the keyboard stays.
    pub(crate) fn app_open(&mut self, task: TaskId, kind: Kind, axis: crate::layout::Axis, effects: &mut Vec<Effect>) {
        // The user opens apps with their own keys and clicks: this is an agent's.
        if !self.by_user && matches!(kind, Kind::App { .. }) && self.pane_open_check(task).is_ok() {
            self.open_beside_talk(task, kind, axis, effects);
        }
    }

    /// Whether `caller` may type into `pane` by `terminal_type`: a task's agent, into a terminal of its
    /// workspace it opened itself, or one the user set to See and act.
    pub fn terminal_type_access(&self, pane: PaneId, caller: Caller) -> Result<TaskId, String> {
        let task = Self::terminal_caller(caller)?;
        self.pane_types(pane, caller)?;
        self.is_terminal(pane).then_some(task).ok_or_else(|| format!("pane {pane} is not a terminal"))
    }

    /// Whether `caller` may close the tab at `index` (`close_tab`; none: the one on show): `tab_access`,
    /// and each of its panes (`pane_types`).
    pub fn tab_closes(&self, index: Option<usize>, caller: Caller) -> Result<(), String> {
        self.tab_access(index, caller)?;
        let panes = self.tab_panes().into_iter().nth(index.unwrap_or(self.active)).unwrap_or_default();
        panes.into_iter().try_for_each(|pane| self.pane_types(pane, caller))
    }

    /// Whether `caller` reaches the tab at `index` (none: the one on show), as `pane_access`.
    pub fn tab_access(&self, index: Option<usize>, caller: Caller) -> Result<(), String> {
        match caller {
            Caller::Anyone => Ok(()),
            Caller::Unknown => Err(STALE_PASS.into()),
            Caller::Task(task) => {
                let own =
                    self.tabs.get(index.unwrap_or(self.active)).is_none_or(|tab| tab.space == self.task_space(task));
                own.then_some(()).ok_or_else(|| {
                    format!("that tab is not in task {task}'s workspace: a task's agent reaches only its own tabs")
                })
            }
        }
    }

    /// Whether `caller` may press a key or move the focused pane now: only while the user is in a pane
    /// it reaches, whatever has the keys (⌘W closes that pane from a list or a box too). In no pane, no
    /// task's agent: the key would be ottospace's.
    pub fn key_access(&self, caller: Caller) -> Result<(), String> {
        self.apart_hands(caller)?;
        match (self.focused, caller) {
            (Some(pane), _) => self.pane_access(pane, caller),
            (None, Caller::Anyone) => Ok(()),
            (None, Caller::Unknown) => Err(STALE_PASS.into()),
            (None, Caller::Task(task)) => {
                Err(format!("the user is in no pane: task {task}'s agent presses no key there"))
            }
        }
    }

    /// The task whose workspace a client's `open_file` goes to (`OpenFile`'s `owner`): `caller`'s, none
    /// for no pass. A made-up or dead pass, or a task's `beside` in another workspace, is refused.
    pub fn file_owner(&self, caller: Caller, beside: Option<PaneId>) -> Result<Option<TaskId>, String> {
        if let Some(pane) = beside {
            self.pane_access(pane, caller)?;
        }
        match caller {
            Caller::Task(task) => Ok(Some(task)),
            Caller::Unknown => Err(STALE_PASS.into()),
            Caller::Anyone => Ok(None),
        }
    }

    /// The workspace `caller`'s task works in, else the one `pane` is in: its tabs, their panes and
    /// each app pane's grant. A made-up or dead pass is refused, never answered as no task.
    pub fn workspace_view(&self, caller: Caller, pane: Option<PaneId>) -> Result<WorkspaceView, String> {
        let (task, space) = match caller {
            Caller::Task(task) => (Some(task), self.task_space(task)),
            Caller::Unknown => return Err(STALE_PASS.into()),
            Caller::Anyone => {
                let tab = pane.and_then(|pane| self.tab_of(pane)).and_then(|id| self.tabs.iter().find(|t| t.id == id));
                let tab = tab.filter(|tab| tab.space != super::Owner::Home);
                (None, tab.ok_or(agent_mode::NO_WORKSPACE)?.space.clone())
            }
        };
        let view = |id: PaneId| {
            let pane = self.pane(id).filter(|_| self.apart(id, caller).is_ok())?;
            // A terminal's is the caller's own: See in one another task's agent opened.
            let grant = match self.is_terminal(id) {
                true => Some(Grant { level: self.terminal_level(id, caller) }),
                false => self.agent.panes.get(&id).copied(),
            };
            let profile = self.profile_of(id).filter(|name| self.profile_rule(name).0 > Level::Off);
            Some(PaneView { id, kind: pane.kind.clone(), cwd: pane.cwd.clone(), grant, profile })
        };
        let tabs = self.tabs.iter().zip(self.tab_panes()).filter(|(tab, _)| tab.space == space);
        let tabs = tabs.map(|(tab, panes)| TabView {
            id: tab.id,
            title: tab.title.clone(),
            panes: panes.into_iter().filter_map(view).collect(),
        });
        let (tabs, name) = (tabs.collect(), self.space_title(&space));
        let others = self.tabs.iter().zip(self.tab_panes()).filter(|(tab, _)| tab.space != space);
        let apps = others
            .flat_map(|(_, panes)| panes)
            .filter(|id| self.agent.panes.contains_key(id) && !self.is_terminal(*id));
        let elsewhere = apps.filter_map(view).collect();
        let profiles = self.profile_views();
        let project = task.and_then(|task| self.project_view(task));
        Ok(WorkspaceView { task, space, name, project, tabs, elsewhere, agent_mode: true, profiles })
    }

    /// The user sees the real destination, never a label supplied by the requesting agent.
    pub(super) fn pane_choice(&self, task: TaskId, id: PaneId) -> Option<crate::ask::Choice> {
        use crate::transcript::{Text, clean};
        let pane = self.pane(id).filter(|_| self.apart(id, Caller::Task(task)).is_ok())?;
        let granted = self.agent.panes.get(&id).is_some_and(|g| g.level >= Level::See);
        let own = self.pane_access(id, Caller::Task(task)).is_ok();
        let label = match &pane.kind {
            Kind::App { name, title, .. } if granted => format!("{name} · {title}"),
            Kind::Web { url, .. } if granted && !self.shows_no_web_page(id) => {
                let host = url.split_once("://")?.1.split(['/', '?', '#']).next()?;
                format!("Web · {host}")
            }
            Kind::Terminal if own => format!("Terminal · {}", pane.cwd.as_deref().unwrap_or("Shell")),
            Kind::File { path } if own => format!("File · {path}"),
            Kind::Explorer { root } if own => format!("Explorer · {root}"),
            Kind::Review { root } if own => format!("Review · {root}"),
            _ => return None,
        };
        let title: String = clean(&label).replace('\n', " ").chars().take(100).collect();
        let tab = self.tab_of(id)?;
        Some(crate::ask::Choice {
            label: Text::new(&format!("{title} · pane {id}")),
            description: Text::new(&format!("Tab {tab}")),
        })
    }

    pub fn pane_question(&self, task: TaskId, panes: Vec<PaneId>) -> Result<crate::ask::TaskQuestion, &'static str> {
        use crate::ask::{MAX_OPTIONS, Question, TaskQuestion};
        use crate::transcript::Text;
        if panes.is_empty()
            || panes.len() > MAX_OPTIONS
            || panes.iter().enumerate().any(|(i, id)| panes[..i].contains(id))
        {
            return Err("choose one to eight distinct pane ids from workspace");
        }
        let options = panes
            .iter()
            .map(|&id| self.pane_choice(task, id).ok_or("pane unavailable to this task"))
            .collect::<Result<_, _>>()?;
        Ok(TaskQuestion {
            panes,
            proof: vec![],
            question: Question {
                header: Text::new("Navigation"),
                question: Text::new("Which pane should open?"),
                options,
                multi: false,
            },
        })
    }

    /// The pane the menu, a level or the key is for: the one named, else the focused one.
    fn agent_pane(&self, pane: Option<PaneId>) -> Option<PaneId> {
        pane.or(self.focused).filter(|pane| self.agent.panes.contains_key(pane))
    }

    pub(super) fn agent_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::AgentLevel { pane, level } => self.agent_level(pane, level, effects),
            Action::AgentMenu { pane, keys } => {
                let Some(pane) = self.agent_pane(pane) else {
                    return effects.push(Effect::Notice { text: agent_mode::FOCUS_APP.into() });
                };
                let open = self.agent.menu.take().is_some_and(|menu| menu.pane == pane);
                if !open {
                    self.agent.menu = Some(Menu { pane, selected: keys.then_some(0) });
                }
            }
            Action::AgentMenuMove { delta } => {
                if let Some(menu) = self.agent.menu.as_mut() {
                    let count = Level::ALL.len() as i64;
                    let from = menu.selected.map_or(if delta > 0 { -1 } else { count }, |at| at as i64);
                    menu.selected = Some((from + i64::from(delta)).rem_euclid(count) as usize);
                }
            }
            Action::AgentMenuChoose { index } => {
                let Some(menu) = self.agent.menu else { return };
                // ↵ with the keys on no item: the menu stays.
                let Some(level) = index.or(menu.selected).and_then(|at| Level::ALL.get(at).copied()) else { return };
                self.agent_level(Some(menu.pane), level, effects);
            }
            Action::AgentMenuClose => self.agent.menu = None,
            Action::AppUsed { task, pane, what, refused, at } => self.app_used(task, pane, what, refused, at),
            Action::AppPictured { task, pane, at, id, kind } => {
                self.app_pictured((task, pane, at), &id, &kind, effects)
            }
            Action::PageUsed { task, pane, at } => self.page_used(task, pane, at, effects),
            _ => {}
        }
    }

    /// The user's level for a pane, for every task: kept as theirs over a restart.
    fn agent_level(&mut self, pane: Option<PaneId>, level: Level, effects: &mut Vec<Effect>) {
        self.agent.menu = None;
        let Some(pane) = self.agent_pane(pane) else {
            return effects.push(Effect::Notice { text: agent_mode::FOCUS_APP.into() });
        };
        // Above its profile's cap: kept at the cap, and the user hears where to change it. The notice
        // names no profile: it is in the state, and an `off` one's name is the user's alone.
        let cap = self.profile_of(pane).map_or(Level::Act, |name| self.profile_rule(&name).0);
        self.agent.chosen.insert(pane, level.min(cap));
        self.mark_level(pane);
        if level > cap {
            let text = format!("This page's profile lets agents {} at most: Agent Permissions… in its ⋯", cap.label());
            effects.push(Effect::Notice { text });
        }
    }

    /// ottospace served (or refused) a task's read of an app pane: its record. A row in the
    /// task's conversation and a use of the dial's Apps station; served, the time, for the limit.
    fn app_used(&mut self, task: TaskId, pane: PaneId, what: AppUse, refused: Option<String>, at: u64) {
        // The shell's own news, never the user's hand.
        if self.by_user {
            return;
        }
        if refused.is_none() && self.agent.panes.contains_key(&pane) {
            self.agent.last.entry(pane).or_default().insert(what, at);
            // Its ghost cursor waits on: the task still works here.
            self.act_act(Action::ActKept { pane, task, status: None, at });
            self.act_whole(pane, task, what, at);
        }
        let app = match self.pane(pane).map(|pane| &pane.kind) {
            Some(Kind::App { name, .. }) if !name.is_empty() => crate::capture::plain(name, 60),
            // Its address is never in a transcript: it may carry a token.
            Some(Kind::Web { .. }) => agent_mode::WEB_PAGE.to_string(),
            _ => agent_mode::NO_NAME.to_string(),
        };
        self.use_told(task, (app, pane), what, refused, at);
    }

    /// A row in the task's conversation: what it did in `app`, in `pane` (`NO_PANE`: a desktop window).
    pub(super) fn use_told(
        &mut self,
        task: TaskId,
        (app, pane): (String, PaneId),
        what: AppUse,
        refused: Option<String>,
        at: u64,
    ) {
        let (label, failed) = (format!("{} {app}", what.verb()), refused.is_some());
        if let Some(chat) = self.chat_mut(&crate::talk::Subject::Task(task)) {
            let used = Notice::AppUsed { what, app, pane, refused, at, picture: None };
            chat.transcript.app_used(used, &label, failed, at);
        }
    }

    /// The picture of a look `app_used` recorded, its file kept by the shell: on that look's row,
    /// for the user. No such row: its file goes.
    fn app_pictured(
        &mut self,
        (task, pane, at): (TaskId, PaneId, u64),
        id: &str,
        kind: &str,
        effects: &mut Vec<Effect>,
    ) {
        // The shell's own news, never the user's hand.
        if self.by_user {
            return;
        }
        let Some(image) = crate::tasks::Pasted::new(id, kind).filter(|image| !self.holds_image(image)) else { return };
        let chat = self.chat_mut(&crate::talk::Subject::Task(task));
        if !chat.is_some_and(|chat| chat.transcript.pictured(pane, at, image.clone())) {
            effects.push(Effect::ImagesDrop { images: vec![image] });
        }
    }
}

/// Why a pane below See is not read, looked at or recorded.
fn off_at(pane: PaneId) -> String {
    format!("agent mode is off on pane {pane}: ask the user to choose See in its header (the robot, or ⌘⌃V)")
}

#[cfg(test)]
mod tests {
    use super::super::Origin;
    use super::*;
    use crate::agent_mode::{LIVE_MS, LIVE_TURN_MS};
    use crate::layout::Axis::Right;

    /// A task's web page, behind: another workspace's terminal is on show.
    fn page_behind() -> (Model, TaskId, PaneId) {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "check the form".into() });
        m.update(Action::ComposeEnter);
        let task = m.tasks.list[0].id;
        m.update(Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false });
        let page = m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).unwrap_or_default();
        m.update(Action::WorkbookNew { uid: "00000000000000ee".into() });
        m.update(Action::Split { axis: Right, kind: Kind::Terminal });
        assert!(!m.shown_panes().contains(&page));
        (m, task, page)
    }

    fn used(m: &mut Model, task: TaskId, pane: PaneId, at: u64) -> Vec<Effect> {
        m.update(Action::PageUsed { task, pane, at }.sent_by(Origin::System))
    }

    /// `task`'s agent's turn `from`; none: no turn.
    fn turn(m: &mut Model, task: TaskId, from: Option<u64>) {
        let subject = crate::talk::Subject::Task(task);
        if m.chat(&subject).is_none() {
            m.chats.push(crate::model::chat::Chat::new(subject.clone()));
        }
        if let Some(chat) = m.chat_mut(&subject) {
            chat.transcript.live = true;
            chat.transcript.turn =
                from.map(|from| crate::transcript::Turn { since: 0, from, tool: None, tokens: None });
        }
    }

    #[test]
    fn a_list_of_steps_is_allowed_as_each_of_its_steps_is() {
        use crate::web_steps::Step;
        let (mut m, task, page) = page_behind();
        let steps = |json: &str| serde_json::from_str::<Vec<Step>>(json).unwrap();
        let read = steps(r#"[{"do":"wait","target":{"role":"dialog"}},{"do":"read"}]"#);
        let click = steps(r#"[{"do":"read"},{"do":"click","target":{"name":"Cancel"}}]"#);
        let caller = Caller::Task(task);
        assert_eq!(m.steps_access(page, caller, &click), Ok(task));
        // No wait after a use: the list paces itself.
        for what in [AppUse::Wait, AppUse::Read, AppUse::Click] {
            m.update(Action::AppUsed { task, pane: page, what, refused: None, at: 5 }.sent_by(Origin::System));
            assert!(m.app_access(page, caller, what, 5).is_err());
        }
        assert_eq!(m.steps_access(page, caller, &click), Ok(task));
        assert!(m.steps_access(page, caller, &[]).is_err());
        assert!(m.steps_access(page, Caller::Anyone, &click).is_err());
        assert!(m.steps_access(page, Caller::Unknown, &click).is_err());
        // At See: a list that only reads.
        m.update(Action::AgentLevel { pane: Some(page), level: Level::See });
        assert_eq!(m.steps_access(page, caller, &read), Ok(task));
        assert!(m.steps_access(page, caller, &click).is_err_and(|why| why.contains("is at See")));
        m.update(Action::AgentLevel { pane: Some(page), level: Level::Off });
        assert!(m.steps_access(page, caller, &read).is_err());
        m.update(Action::AgentLevel { pane: Some(page), level: Level::Act });
        m.update(Action::SetFeatures { features: m.features.clone().with(Feature::WebDevtools, false) });
        assert_eq!(m.steps_access(page, caller, &click), Err(Feature::WebDevtools.off().into()));
    }

    /// The user's stop counts as it is sent; a turn that ends by itself is none.
    #[test]
    fn a_stop_counts_at_once_and_a_turns_end_does_not() {
        let (mut m, task, _) = page_behind();
        turn(&mut m, task, Some(3));
        turn(&mut m, task, None);
        assert_eq!(m.stops(task), 0);
        turn(&mut m, task, Some(4));
        m.update(Action::SpaceOpen { space: m.task_space(task) });
        let effects = m.update(Action::TalkInterrupt);
        assert!(effects.iter().any(|effect| matches!(effect, Effect::AgentInterrupt { .. })), "{effects:?}");
        assert_eq!(m.stops(task), 1, "its turn still runs until the agent says");
    }

    #[test]
    fn a_page_a_task_uses_is_live_behind_until_its_use_ends() {
        let (mut m, task, page) = page_behind();
        assert!(!m.web_paints(page), "unused: hidden");
        m.update(Action::PageUsed { task, pane: page, at: 1_000 }.sent_by(Origin::Socket));
        assert!(!m.web_paints(page), "a client's");
        let focused = m.focused;
        assert!(used(&mut m, task, page, 1_000).contains(&Effect::WebPaints { pane: page }));
        assert!(m.web_paints(page));
        assert_eq!((m.pages_behind(), m.focused), (vec![(page, vec![task])], focused));
        // Used again: from then.
        used(&mut m, task, page, 5_000);
        assert_eq!(m.page_use_ends(), Some(5_000 + LIVE_MS));
        m.update(Action::Tick { now: 4_999 + LIVE_MS });
        assert!(m.web_paints(page));
        let ended = m.update(Action::Tick { now: 5_000 + LIVE_MS });
        assert!(ended.contains(&Effect::WebPaints { pane: page }) && !m.web_paints(page));
    }

    #[test]
    fn a_page_used_in_a_turn_is_live_until_that_turn_ends_or_it_is_long_unused() {
        let (mut m, task, page) = page_behind();
        turn(&mut m, task, Some(1));
        used(&mut m, task, page, 1_000);
        m.update(Action::Tick { now: 1_000 + LIVE_MS });
        assert!(m.web_paints(page), "its agent thinks");
        // A queued message's turn follows at once: it has not used the page.
        turn(&mut m, task, Some(9));
        m.update(Action::Tick { now: 1_001 + LIVE_MS });
        assert!(!m.web_paints(page), "its turn over");
        used(&mut m, task, page, 100_000);
        m.update(Action::Tick { now: 100_000 + LIVE_TURN_MS });
        assert!(!m.web_paints(page), "long unused");
    }

    #[test]
    fn a_page_two_tasks_use_is_live_until_both_are_done() {
        let (mut m, task, page) = page_behind();
        let known = crate::compose::Known::default();
        m.update(Action::TaskFromLine { line: "other".into(), known, open: false, body: None, by: None });
        let other = m.tasks.list.iter().map(|t| t.id).find(|id| *id != task).unwrap_or_default();
        turn(&mut m, task, Some(1));
        turn(&mut m, other, Some(1));
        used(&mut m, task, page, 1_000);
        used(&mut m, other, page, 2_000);
        assert_eq!(m.pages_behind(), vec![(page, vec![other, task])]);
        turn(&mut m, other, None);
        used(&mut m, other, 999, 3_000);
        assert_eq!((m.web_paints(page), m.pages_behind()), (true, vec![(page, vec![task])]));
        turn(&mut m, task, None);
        used(&mut m, task, 999, 4_000);
        assert!(!m.web_paints(page));
    }

    #[test]
    fn off_or_going_there_ends_what_the_bar_says() {
        let (mut m, task, page) = page_behind();
        used(&mut m, task, page, 1_000);
        m.update(Action::Focus { pane: page });
        assert_eq!((m.pages_behind(), m.web_paints(page)), (vec![], true), "on show");
        m.update(Action::AgentLevel { pane: Some(page), level: Level::Off });
        assert!(m.agent.using.is_empty());
    }
}
