//! While a call's members work apart, whose panes each reaches: its own and the user's, never another
//! member's, unless the user's line said `+shared`. What a request may do is asked here (`docs/ai/agents-call.md`).

use std::collections::BTreeMap;

use super::{Action, Kind, Model, PaneId};
use crate::tasks::{Caller, TaskId};

/// Why a member's key, label or unowned pane is refused: it lands wherever the user is, another member's tab too.
pub const HANDS: &str = "your call's agents work apart: open panes with open_file, web_open, terminal_open or split, \
                         and press no key, label or picker";

impl Action {
    /// The task whose agent asked for a pane by it.
    pub(super) fn opener(&self) -> Option<TaskId> {
        match self {
            Action::OpenOwned { owner, .. } => Some(*owner),
            Action::OpenFile { owner, .. } | Action::OpenPage { owner, .. } => *owner,
            Action::WebOpen { task, .. } | Action::TerminalOpen { task } => Some(*task),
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

    /// Whether the agent whose request this step runs, if one's, reaches `pane` (`apart`): its file moves or
    /// reloads no viewer or page of another's.
    pub(super) fn asker_reaches(&self, pane: PaneId) -> bool {
        self.agent.asker.is_none_or(|task| self.apart(pane, Caller::Task(task)).is_ok())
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

    /// Each pane there and what it shows, before a step a task's agent asked for.
    pub(super) fn panes_were(&self) -> BTreeMap<PaneId, std::mem::Discriminant<Kind>> {
        self.panes.iter().map(|pane| (pane.id, std::mem::discriminant(&pane.kind))).collect()
    }

    /// The panes `owner`'s step opened or filled are its, until they close.
    pub(super) fn panes_made(&mut self, owner: TaskId, were: &BTreeMap<PaneId, std::mem::Discriminant<Kind>>) {
        for pane in &self.panes {
            if were.get(&pane.id) != Some(&std::mem::discriminant(&pane.kind)) {
                self.agent.made.insert(pane.id, owner);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Origin;
    use super::super::rounds::tests::{gone, says, system, working};
    use super::*;
    use crate::agent_mode::AppUse;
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
