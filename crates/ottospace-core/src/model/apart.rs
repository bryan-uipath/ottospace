//! While a call's members work apart, whose panes each reaches: its own and the user's, never another
//! member's, unless the user's line said `+shared`. What a request may do is asked here (`docs/ai/agents-call.md`).

use super::{Action, Effect, Model, PaneId};
use crate::marks::{Mark, MarkInput, MarkOf, MarkRef};
use crate::tasks::{Caller, TaskId};

/// Why a member's key, label or act on what is on show is refused: it lands wherever the user is, another
/// member's pane too.
const HANDS: &str = "your call's agents work apart: name a pane of yours, or open one with open_file, open_app, \
                         web_open, terminal_open or split; nothing here acts on what is on show";
/// Why one may not use a mark: it says nothing of whose, nor that its pane is closed.
const NO_MARK: &str = "that mark is not one of yours or the user's open panes: your call's agents work apart";
/// Why one may not give a letter another's mark has.
const LETTER_TAKEN: &str = "that letter is taken";

impl Action {
    /// The task whose agent asked for a pane, or filed a line, by it.
    pub(super) fn asker(&self) -> Option<TaskId> {
        match self {
            Action::OpenOwned { owner, .. } => Some(*owner),
            Action::OpenFile { owner, .. } | Action::OpenPage { owner, .. } => *owner,
            Action::WebOpen { task, .. } | Action::TerminalOpen { task } | Action::AppHost { task, .. } => Some(*task),
            Action::TaskFromLine { by, .. } => *by,
            _ => None,
        }
    }
}

impl Model {
    /// `caller`'s call, while it is a member of one whose members work apart.
    fn sealed(&self, caller: Caller) -> Option<(TaskId, TaskId)> {
        let Caller::Task(id) = caller else { return None };
        let host = self.tasks.host(id);
        let call = self.tasks.get(host)?.board.as_ref()?;
        (host != id && call.phase.waits() && !call.shared).then_some((id, host))
    }

    /// Whether `caller` reaches `pane`, by its call's rule alone.
    pub fn apart(&self, pane: PaneId, caller: Caller) -> Result<(), String> {
        let Some((id, host)) = self.sealed(caller) else { return Ok(()) };
        let by = self.agent.made.get(&pane).copied();
        let others = by.is_some_and(|by| by != id && by != host && self.tasks.host(by) == host);
        if !others {
            return Ok(());
        }
        Err(format!("pane {pane} is another agent's of your call: you work apart until each has answered"))
    }

    /// Whether the agent whose request this step runs, if one's, reaches `pane` (`apart`): what it opens
    /// fills, covers, moves or reloads no pane of another's.
    pub(super) fn asker_reaches(&self, pane: PaneId) -> bool {
        self.agent.asker.is_none_or(|task| self.apart(pane, Caller::Task(task)).is_ok())
    }

    /// Whether it may know of `mark`, as `asker_reaches`.
    pub(super) fn asker_knows(&self, mark: &Mark) -> bool {
        self.agent.asker.is_none_or(|task| self.apart_mark(mark, Caller::Task(task)).is_ok())
    }

    /// The panes `caller` may not know of (`apart`).
    pub fn apart_panes(&self, caller: Caller) -> Vec<PaneId> {
        self.agent.made.keys().copied().filter(|pane| self.apart(*pane, caller).is_err()).collect()
    }

    /// Whether `caller` may press keys, choose labels or open what names no owner.
    pub fn apart_hands(&self, caller: Caller) -> Result<(), String> {
        self.sealed(caller).map_or(Ok(()), |_| Err(HANDS.into()))
    }

    /// Whether `caller` may change task `id`: not another agent of its call.
    pub fn apart_task(&self, id: TaskId, caller: Caller) -> Result<(), String> {
        match self.sealed(caller) {
            Some((own, host)) if id != own && self.tasks.host(id) == host => {
                Err(format!("task {id} is another agent's of your call: you work apart until each has answered"))
            }
            _ => Ok(()),
        }
    }

    /// Whether `caller` reaches the tab at `index`: every pane in it.
    pub fn apart_tab(&self, index: usize, caller: Caller) -> Result<(), String> {
        let panes = self.tab_panes().into_iter().nth(index).unwrap_or_default();
        panes.into_iter().try_for_each(|pane| self.apart(pane, caller))
    }

    /// Whether `caller` may know of `mark` and use it: by the pane or tab it stands for.
    pub fn apart_mark(&self, mark: &Mark, caller: Caller) -> Result<(), String> {
        if self.sealed(caller).is_none() {
            return Ok(());
        }
        match (self.mark_pane(mark), self.mark_tab(mark)) {
            (Some(pane), _) => self.apart(pane, caller).is_ok(),
            (_, Some(tab)) => self.apart_tab(tab, caller).is_ok(),
            // Not open: whose it was is not known.
            _ => false,
        }
        .then_some(())
        .ok_or_else(|| NO_MARK.into())
    }

    /// Whether `caller` may give a mark the letter `key`: it moves from the mark that has it (`Marks::set_key`).
    pub fn apart_letter(&self, key: char, caller: Caller) -> Result<(), String> {
        let has = self.marks.find(&MarkRef::Key(key)).and_then(|id| self.marks.get(id));
        has.map_or(Ok(()), |mark| self.apart_mark(mark, caller).map_err(|_| LETTER_TAKEN.into()))
    }

    /// Whether `caller` may mark `of`, or change its mark.
    pub fn apart_mark_of(&self, of: MarkOf, caller: Caller) -> Result<(), String> {
        match of {
            MarkOf::Pane(Some(pane)) => self.apart(pane, caller),
            MarkOf::Tab(Some(id)) => {
                let index = self.tabs.iter().position(|tab| tab.id == id);
                index.map_or(Ok(()), |index| self.apart_tab(index, caller))
            }
            MarkOf::Pane(None) | MarkOf::Tab(None) => self.apart_hands(caller),
        }
    }

    /// Whether `caller` may take back the last snooze, hold or dismiss (`TaskUndo`): not of another agent's task.
    pub fn apart_undo(&self, caller: Caller) -> Result<(), String> {
        self.tasks.undoes().map_or(Ok(()), |id| self.apart_task(id, caller))
    }

    /// Whether `caller` may know of session `id` of `runner` and act on it: not one of another agent of its
    /// call, nor one run in a pane that agent opened.
    pub fn apart_session(&self, runner: &str, id: &str, caller: Caller) -> Result<(), String> {
        if let Some(task) = self.session_task(runner, id) {
            self.apart_task(task, caller)?;
        }
        let pane = self.runs_in(runner, id).or_else(|| self.found_pane(self.session(runner, id)?));
        pane.map_or(Ok(()), |pane| self.apart(pane, caller))
    }

    /// Whether what the user types now is about a pane or mark `caller` may not know of.
    pub fn apart_typing(&self, caller: Caller) -> bool {
        match &self.mark_input {
            Some(MarkInput::Rename { mark, .. } | MarkInput::SetKey { mark }) => {
                self.marks.get(*mark).is_some_and(|mark| self.apart_mark(mark, caller).is_err())
            }
            Some(MarkInput::Address { pane, .. } | MarkInput::Comment { pane, .. }) => {
                self.apart(*pane, caller).is_err()
            }
            _ => false,
        }
    }

    /// Task `id`'s line for the new-task box, to be the user's own there (Edit as new task). A `+shared` that
    /// would count there and its call was not given was maybe an agent's: it goes.
    pub fn refiled(&self, id: TaskId) -> Option<String> {
        let task = self.tasks.get(id)?;
        let line = task.line.clone().unwrap_or_else(|| task.title.clone());
        let given = task.board.as_ref().is_some_and(|call| call.shared);
        Some(if given { line } else { crate::compose::unshared(line) })
    }

    /// The panes `effects` say this step opened or filled are its asker's, until they close; an empty one of an
    /// agent's that the user filled is the user's.
    pub(super) fn panes_made(&mut self, effects: &[Effect], by_user: bool) {
        for effect in effects {
            let Effect::Opened(pane) = effect else { continue };
            if let Some(task) = self.agent.asker {
                #[cfg(test)]
                assert!(self.asker_reaches(*pane), "task {task} took pane {pane} of {:?}", self.agent.made.get(pane));
                self.agent.made.insert(*pane, task);
            } else if by_user {
                self.agent.made.remove(pane);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::rounds::tests::{gone, says, system, working};
    use super::super::{Kind, Origin};
    use super::*;
    use crate::agent_mode::AppUse;
    use crate::features::Feature;
    use crate::layout::Axis::Right;
    use crate::web_steps::Step;

    const BOB: Caller = Caller::Task(2);
    const ALICE: Caller = Caller::Task(3);

    fn socket(m: &mut Model, action: Action) -> PaneId {
        let before: Vec<PaneId> = m.panes.iter().map(|pane| pane.id).collect();
        m.update(action.sent_by(Origin::Socket));
        let new: Vec<PaneId> = m.panes.iter().map(|pane| pane.id).filter(|id| !before.contains(id)).collect();
        let [pane] = new[..] else { panic!("{new:?}") };
        pane
    }

    fn file(path: &str, owner: TaskId) -> Action {
        let (beside, at, owner) = (None, None, Some(owner));
        Action::OpenFile { path: path.into(), axis: Right, beside, reuse: false, at, owner, tab: false }
    }

    /// bob and alice at work, their task's workspace on show, the user's terminal in it.
    fn at_work() -> (Model, PaneId) {
        let (mut m, _) = working();
        m.update(Action::SpaceOpen { space: super::super::Owner::Task { id: 1 } });
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        let users = m.focused.unwrap();
        (m, users)
    }

    /// Each way to see or drive a pane, by whether `caller` may.
    fn ways(m: &Model, pane: PaneId, caller: Caller) -> Vec<(&'static str, bool)> {
        let Caller::Task(task) = caller else { panic!() };
        let mut ways = vec![
            ("reads: capture, wait, pane_snapshot, the state's text", m.pane_reads(pane, caller).is_ok()),
            ("reaches: move_pane, drop_pane, split beside", m.pane_access(pane, caller).is_ok()),
            ("beside: open_file", m.file_owner(caller, Some(pane)).is_ok()),
            ("listed: workspace", {
                let view = m.workspace_view(caller, None).unwrap();
                view.tabs.iter().flat_map(|tab| &tab.panes).chain(&view.elsewhere).any(|p| p.id == pane)
            }),
            ("focus, enter, fit", m.apart(pane, caller).is_ok()),
        ];
        match m.pane(pane).unwrap().kind {
            Kind::Terminal => ways.push(("films: pane_record_start", m.pane_record_check(pane, task).is_ok())),
            Kind::Web { .. } => {
                let used = [AppUse::Read, AppUse::Look, AppUse::Console, AppUse::Network, AppUse::Wait];
                ways.push((
                    "sees: app_read, app_look, web_*",
                    used.iter().all(|u| m.app_may(pane, caller, *u).is_ok()),
                ));
                ways.push(("drives: web_go", m.app_may(pane, caller, AppUse::Go).is_ok()));
                ways.push(("steps: web_steps", m.steps_access(pane, caller, &[Step::Key { key: "a".into() }]).is_ok()));
                ways.push(("asks: pane_focus", m.pane_question(task, vec![pane]).is_ok()));
            }
            _ => {}
        }
        ways
    }

    fn open(ways: Vec<(&'static str, bool)>) -> Vec<&'static str> {
        ways.into_iter().filter_map(|(way, may)| may.then_some(way)).collect()
    }

    #[test]
    fn a_member_reaches_no_pane_another_opened() {
        let (mut m, _) = at_work();
        let web = |task| Action::WebOpen { task, url: "https://example.com/".into(), profile: None };
        let owned = |kind| Action::OpenOwned { kind, axis: Right, beside: None, cwd: None, owner: 2 };
        for (what, action) in [
            ("terminal_open", Action::TerminalOpen { task: 2 }),
            ("split", owned(Kind::Terminal)),
            ("web_open", web(2)),
            ("open_app", {
                let kind = Kind::App { window: 1, title: "w1".into(), bundle: None, name: "app".into() };
                Action::AppHost { task: 2, kind, axis: Right }
            }),
            ("open_file", file("/w/a.rs", 2)),
            (
                "open_file, a page",
                Action::OpenPage { path: "/w/a.html".into(), beside: None, owner: Some(2), tab: false },
            ),
        ] {
            let pane = socket(&mut m, action);
            assert_eq!(open(ways(&m, pane, ALICE)), Vec::<&str>::new(), "alice on bob's {what}");
            assert!(m.pane_access(pane, ALICE).unwrap_err().contains("work apart"), "{what}: says why");
            assert!(m.apart(pane, BOB).is_ok() && m.pane_reads(pane, BOB).is_ok(), "bob's own {what}");
            assert!(m.apart(pane, Caller::Anyone).is_ok(), "no pass: as ever");
        }
    }

    #[test]
    fn the_users_own_level_on_a_members_terminal_shares_it_with_no_other() {
        let (mut m, _) = at_work();
        let pane = socket(&mut m, Action::TerminalOpen { task: 2 });
        m.update(Action::AgentLevel { pane: Some(pane), level: crate::agent_mode::Level::Act });
        assert!(m.pane_types(pane, BOB).is_ok() && m.terminal_type_access(pane, ALICE).is_err());
        // Nor does a tab that holds it close.
        assert!(m.tab_closes(None, ALICE).is_err());
    }

    #[test]
    fn a_member_reads_the_users_panes_by_the_rules_of_any_task() {
        let (m, users) = at_work();
        for caller in [BOB, ALICE] {
            assert!(m.pane_reads(users, caller).is_ok() && m.pane_types(users, caller).is_err());
        }
    }

    #[test]
    fn a_member_presses_no_key_and_changes_no_other_agents_task() {
        let (m, _) = at_work();
        assert!(m.key_access(ALICE).is_err() && m.apart_hands(ALICE).is_err());
        assert!(m.apart_task(2, ALICE).is_err() && m.apart_task(1, ALICE).is_err() && m.apart_task(3, ALICE).is_ok());
        assert!(m.apart_task(2, Caller::Anyone).is_ok() && m.key_access(Caller::Anyone).is_ok());
    }

    #[test]
    fn a_members_open_file_moves_no_viewer_of_anothers() {
        let (mut m, _) = at_work();
        let at = crate::viewer::Lines::new;
        let lines = |owner, first| {
            let (path, axis, beside) = ("/w/a.rs".to_string(), Right, None);
            Action::OpenFile { path, axis, beside, reuse: false, at: at(first, first), owner: Some(owner), tab: false }
        };
        let bobs = socket(&mut m, lines(2, 5));
        let marked = m.viewer(bobs).unwrap().marked;
        let alices = socket(&mut m, lines(3, 9));
        assert_eq!(m.viewer(bobs).unwrap().marked, marked);
        assert!(m.apart(alices, BOB).is_err());
        let page = |owner| Action::OpenPage { path: "/w/a.html".into(), beside: None, owner: Some(owner), tab: false };
        assert_ne!(socket(&mut m, page(2)), socket(&mut m, page(3)));
    }

    /// An open with no pane named fills no empty pane of another's, nor goes in front of its file.
    #[test]
    fn a_members_open_takes_no_place_of_anothers() {
        let empty = Action::OpenOwned { kind: Kind::Empty, axis: Right, beside: None, cwd: None, owner: 2 };
        let shell = Action::OpenOwned { kind: Kind::Terminal, axis: Right, beside: None, cwd: None, owner: 3 };
        let page = |owner| Action::OpenPage { path: "/w/b.html".into(), beside: None, owner: Some(owner), tab: true };
        let tabbed = |path: &str, owner| {
            let (path, axis, owner) = (path.into(), Right, Some(owner));
            Action::OpenFile { path, axis, beside: None, reuse: false, at: None, owner, tab: true }
        };
        for on_show in [true, false] {
            for (bobs, alices) in [
                (empty.clone(), file("/w/b.rs", 3)),
                (empty.clone(), shell.clone()),
                (empty.clone(), page(3)),
                (file("/w/a.rs", 2), tabbed("/w/b.rs", 3)),
                (file("/w/a.rs", 2), page(3)),
            ] {
                let (mut m, _) = working();
                m.update(Action::SpaceOpen { space: super::super::Owner::Task { id: 1 } });
                let bobs = socket(&mut m, bobs);
                m.update(Action::Focus { pane: bobs });
                if !on_show {
                    m.update(Action::SpaceOpen { space: super::super::Owner::Home });
                }
                let kind = m.pane(bobs).unwrap().kind.clone();
                let alices = socket(&mut m, alices);
                assert_eq!((m.agent.made.get(&bobs), &m.pane(bobs).unwrap().kind), (Some(&2), &kind));
                assert_eq!((m.agent.made.get(&alices), m.stack_of(bobs).is_none()), (Some(&3), true), "{kind:?}");
            }
        }
    }

    #[test]
    fn a_members_line_names_nothing_of_anothers() {
        let (mut m, _) = at_work();
        let bobs = socket(&mut m, Action::TerminalOpen { task: 2 });
        m.panes.iter_mut().find(|pane| pane.id == bobs).unwrap().cwd = Some("/w/secret".into());
        let of = MarkOf::Pane(Some(bobs));
        m.update(Action::MarkAdd { of, name: Some("hers".into()), key: None, uid: "a".into(), cwds: Vec::new() });
        for (by, refs) in [(3, 0), (2, 2)] {
            let (known, line) = (crate::compose::Known::default(), "look ^secret ^hers".to_string());
            m.update(
                Action::TaskFromLine { line, known, open: false, body: None, by: Some(by) }.sent_by(Origin::Socket),
            );
            assert_eq!(m.tasks.list.last().unwrap().refs.len(), refs, "by {by}");
        }
    }

    #[test]
    fn a_line_filed_again_has_only_the_users_shared() {
        let (mut m, _) = at_work();
        m.tasks.get_mut(1).unwrap().line = Some("@bob @alice +Shared why? +sharedly".into());
        assert_eq!(m.refiled(1).as_deref(), Some("@bob @alice why? +sharedly"));
        m.tasks.get_mut(1).unwrap().board.as_mut().unwrap().shared = true;
        assert_eq!(m.refiled(1).as_deref(), Some("@bob @alice +Shared why? +sharedly"));
        // In a sentence it is text. With calls off too it goes: they may be on by the time ↵ is pressed.
        let mut refiled = |line: &str, calls| {
            let task = m.tasks.get_mut(1).unwrap();
            (task.line, task.board) = (Some(line.into()), None);
            m.features = m.features.with(Feature::Calls, calls);
            m.refiled(1).unwrap()
        };
        for line in ["@bob @alice why does +shared fail?", "document the +shared flag >app", "@bob +shared why?"] {
            assert_eq!(refiled(line, true), line);
        }
        assert_eq!(refiled("+shared @bob +shared @alice why?", true), "@bob @alice why?");
        assert_eq!(refiled("document the +shared flag >app", false), "document the +shared flag >app");
        assert_eq!(refiled("@bob @alice +shared why?", false), "@bob @alice why?");
    }

    /// The user's own terminal in the empty pane a member made is the user's, open to all as ever.
    #[test]
    fn a_pane_the_user_fills_is_the_users() {
        let (mut m, _) = at_work();
        let empty = Action::OpenOwned { kind: Kind::Empty, axis: Right, beside: None, cwd: None, owner: 2 };
        let pane = socket(&mut m, empty);
        m.update(Action::Focus { pane });
        assert!(m.apart(pane, ALICE).is_err());
        m.update(Action::Open { kind: Kind::Terminal, axis: Right, beside: None });
        assert_eq!(m.pane(pane).unwrap().kind, Kind::Terminal, "filled in place");
        assert!(m.apart(pane, ALICE).is_ok() && m.pane_reads(pane, ALICE).is_ok());
    }

    #[test]
    fn an_empty_pane_a_conversation_the_user_opens_fills_is_the_users() {
        for (origin, users) in [(Origin::Socket, false), (Origin::User, true)] {
            let (mut m, _) = at_work();
            let empty = Action::OpenOwned { kind: Kind::Empty, axis: Right, beside: None, cwd: None, owner: 2 };
            let pane = socket(&mut m, empty);
            let talk = m.panes.iter().find(|p| matches!(p.kind, Kind::Conversation { .. })).map(|p| p.id);
            m.update(Action::Close { pane: talk });
            // As the user's ⌘L opens it, or something else does; the next step gives it the pane.
            m.talk.as_mut().unwrap().open = true;
            m.update(Action::Focus { pane }.sent_by(origin));
            assert!(matches!(m.pane(pane).unwrap().kind, Kind::Conversation { .. }), "{:?}", m.pane(pane));
            assert_eq!(m.apart(pane, ALICE).is_ok(), users, "{origin:?}");
        }
    }

    /// The file a program in bob's terminal waits for (`ottospace edit --wait`) is his, as the terminal is.
    #[test]
    fn a_file_a_members_program_waits_for_is_its_own() {
        let (mut m, _) = at_work();
        let terminal = socket(&mut m, Action::TerminalOpen { task: 2 });
        let (path, program) = ("/w/.git/COMMIT_EDITMSG".to_string(), Some("git".to_string()));
        let wait = super::super::program_edit::Step::Ask { ticket: 1, terminal, path, program };
        let pane = socket(&mut m, Action::ProgramEdit { wait });
        assert!(m.apart(pane, ALICE).is_err() && m.apart(pane, BOB).is_ok());
    }

    #[test]
    fn a_window_a_members_app_opens_is_its_own_until_the_user_takes_it() {
        let (mut m, _) = at_work();
        let app = |window| Kind::App { window, title: format!("w{window}"), bundle: None, name: "app".into() };
        let bobs = socket(&mut m, Action::AppHost { task: 2, kind: app(1), axis: Right });
        for (window, origin, hers) in [(2, Origin::System, false), (3, Origin::User, true)] {
            m.update(Action::Adopt { kind: app(window), beside: Some(bobs), seen: None }.sent_by(origin));
            let pane = m.panes.last().unwrap().id;
            assert_eq!((m.apart(pane, ALICE).is_ok(), m.apart(pane, BOB).is_ok()), (hers, true), "{origin:?}");
        }
    }

    /// A `claude` bob runs in his own terminal is no task's, and in the call's checkout: alice searches none of it.
    #[test]
    fn a_session_in_anothers_pane_is_not_searched() {
        let (mut m, users) = at_work();
        let bobs = socket(&mut m, Action::TerminalOpen { task: 2 });
        let at = |pane, id: &str| crate::sessions::InPane {
            pane,
            runner: "claude".into(),
            id: id.into(),
            len: None,
            last_activity: Some(1),
            waits_for: None,
            cwd: None,
            busy: false,
        };
        system(&mut m, Action::SessionsInPanes { found: vec![at(bobs, "bobs"), at(users, "users")] });
        let skips = |m: &Model, of, id: &str| m.sessions_unsearched(of).contains(&("claude".into(), id.into()));
        assert!(skips(&m, 3, "bobs"));
        assert!(!skips(&m, 2, "bobs") && !skips(&m, 1, "bobs") && !skips(&m, 3, "users"));
        m.tasks.get_mut(1).unwrap().board.as_mut().unwrap().shared = true;
        assert!(!skips(&m, 3, "bobs"));
    }

    #[test]
    fn a_member_knows_no_mark_of_anothers_pane() {
        let (mut m, users) = at_work();
        let bobs = socket(&mut m, Action::TerminalOpen { task: 2 });
        let marked = |m: &mut Model, pane, uid: &str| {
            let (of, uid) = (MarkOf::Pane(Some(pane)), uid.to_string());
            m.update(Action::MarkAdd { of, name: None, key: None, uid, cwds: Vec::new() });
            m.marks.get(m.mark_of(of).unwrap()).unwrap().clone()
        };
        let (theirs, own) = (marked(&mut m, bobs, "a"), marked(&mut m, users, "b"));
        assert!(m.apart_mark(&theirs, ALICE).is_err() && m.apart_mark(&theirs, BOB).is_ok());
        assert!(m.apart_mark(&own, ALICE).is_ok() && m.apart_mark(&theirs, Caller::Task(1)).is_ok());
        let of = |pane| MarkOf::Pane(pane);
        assert!(m.apart_mark_of(of(Some(bobs)), ALICE).is_err() && m.apart_mark_of(of(Some(bobs)), BOB).is_ok());
        assert!(m.apart_mark_of(of(None), ALICE).is_err() && m.apart_mark_of(MarkOf::Tab(None), ALICE).is_err());
        let tab = m.tab_of(bobs).unwrap();
        assert!(m.apart_mark_of(MarkOf::Tab(Some(tab)), ALICE).is_err());
        // A letter given moves off the mark that has it.
        let letter = |m: &Model, uid: &str| m.marks.list.iter().find(|mark| mark.uid == uid).unwrap().key;
        m.marks.set_key(theirs.id, Some('b'));
        assert_eq!(m.apart_letter('B', ALICE), Err(LETTER_TAKEN.into()));
        assert!(m.apart_letter('b', BOB).is_ok() && m.apart_letter('c', ALICE).is_ok());
        m.marks.set_key(own.id, Some('b'));
        assert_eq!((letter(&m, "a"), letter(&m, "b")), (None, Some('b')));
        // A name taken is not: the new mark's gets a number.
        m.marks.rename(own.id, &theirs.name);
        assert_eq!(m.marks.get(theirs.id).unwrap().name, theirs.name);
        // Closed, whose it was is not known: no member's.
        m.update(Action::Close { pane: Some(bobs) });
        assert!(m.apart_mark(&theirs, ALICE).is_err() && m.apart_mark(&theirs, Caller::Anyone).is_ok());
    }

    #[test]
    fn a_member_takes_back_no_act_on_another_agents_task() {
        let (mut m, _) = at_work();
        assert!(m.apart_undo(ALICE).is_ok(), "nothing to take back");
        for (id, may) in [(1, false), (2, false), (3, true)] {
            m.tasks.hold(id);
            assert_eq!((m.tasks.undoes(), m.apart_undo(ALICE).is_ok()), (Some(id), may));
        }
        assert!(m.apart_undo(Caller::Anyone).is_ok());
    }

    #[test]
    fn a_shared_call_seals_nothing() {
        let (mut m, _) = at_work();
        let pane = socket(&mut m, Action::TerminalOpen { task: 2 });
        assert!(m.pane_reads(pane, ALICE).is_err());
        m.tasks.get_mut(1).unwrap().board.as_mut().unwrap().shared = true;
        assert!(m.pane_reads(pane, ALICE).is_ok() && m.apart_hands(ALICE).is_ok() && m.apart_panes(ALICE).is_empty());
        // See alone, as any task's agent in another's terminal.
        assert!(m.pane_types(pane, ALICE).is_err());
    }

    #[test]
    fn once_the_mediator_starts_nothing_is_sealed() {
        let (mut m, _) = at_work();
        let pane = socket(&mut m, Action::TerminalOpen { task: 2 });
        says(&mut m, crate::talk::Subject::Task(2), "38 queries");
        assert!(m.apart(pane, ALICE).is_err(), "bob through, alice still at work");
        assert!(m.pane_reads(pane, Caller::Task(1)).is_ok(), "the mediator's access is as ever");
        says(&mut m, crate::talk::Subject::Task(3), "bcrypt");
        for id in [2, 3] {
            gone(&mut m, crate::talk::Subject::Task(id));
        }
        system(&mut m, Action::Tick { now: 100_000 });
        assert!(!m.call_waits(1));
        assert!(m.pane_reads(pane, ALICE).is_ok() && m.apart_task(2, ALICE).is_ok());
    }
}
