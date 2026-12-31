//! The code view of a task on a machine: its worktree there as last looked at, never this Mac's checkout. The
//! shell fetches a snapshot and says its commit; its change is read as another pull request's is, from local
//! objects. Design: `docs/ai/remote-workers/plan.md` §13.

use std::sync::Arc;

use super::Model;
use super::city::At;
use crate::features::Feature;
use crate::review::{Change, Listing, commit_id};
use crate::talk::Subject;
use crate::tasks::TaskId;
use crate::workers::{JobState, Link, WorkerId};

/// A machine's worktree as last looked at.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Look {
    /// What shows; `Unlisted`: nothing yet.
    pub(super) shown: Arc<Change>,
    /// A newer one, being read: the one before shows till then.
    next: Option<Arc<Change>>,
    /// Why the last look failed.
    why: Option<String>,
}

/// What the shell is to look at.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub task: TaskId,
    pub worker: WorkerId,
    pub job: String,
    /// The checkout here whose repository takes its objects.
    pub dir: String,
    pub now: Now,
}

/// Another than at the last look: another is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// Its link is up, and no task moves from or to it.
    pub free: bool,
    /// Its agent is in a turn.
    pub busy: bool,
    /// The code view is open.
    pub open: bool,
}

impl Model {
    /// The task whose machine's worktree the code view shows: the one on show, no other checkout picked there.
    pub fn code_away(&self) -> Option<TaskId> {
        let tab = self.tabs.get(self.active)?;
        let id = tab.space.task().filter(|_| tab.folder.is_none() && self.rail_picked().is_none())?;
        self.tasks.get(id)?.machine?;
        self.task_worktree(id).map(|_| id)
    }

    /// Its machine's name.
    pub fn code_away_on(&self) -> Option<&str> {
        self.machine_of(self.tasks.get(self.code_away()?)?)
    }

    /// The change place `at` shows, however far it is read. A machine's task has its own in the code view alone:
    /// elsewhere none, for this Mac's checkout is not what its agent changes.
    pub(super) fn change_at(&self, at: At) -> Option<&Arc<Change>> {
        if at == At::Rail
            && let Some(id) = self.code_away()
        {
            return self.looks.get(&id).map(|look| &look.shown);
        }
        let away = self.city_task(at).and_then(|id| self.tasks.get(id)).is_some_and(|task| task.machine.is_some());
        // A checkout the user picked, or opened there, is its own.
        let tab = self.tab_at(at).and_then(|id| self.tabs.iter().find(|tab| tab.id == id));
        let picked = tab.is_some_and(|tab| tab.folder.is_some()) || at == At::Rail && self.rail_picked().is_some();
        self.changes.get(self.empty_folder(at)?).filter(|_| !away || picked)
    }

    /// What to look at now; none: nothing of a machine is on show, or it has none yet.
    pub fn look_asked(&self) -> Option<Asked> {
        let on = self.features.on(Feature::SideRail) && self.features.on(Feature::Workers);
        let task = self.code_away().filter(|_| on)?;
        let job = self.tasks.get(task)?.job.as_ref().filter(|job| job.stage != JobState::Gone)?;
        self.workers.iter().find(|w| w.id == job.worker)?;
        let now = Now {
            free: self.look_free(job.worker),
            busy: self.chat(&Subject::Task(task)).is_some_and(|chat| chat.transcript.busy()),
            open: self.code_open(),
        };
        let (worker, job, dir) = (job.worker, job.id.clone(), self.task_worktree(task)?.to_string());
        Some(Asked { task, worker, job, dir, now })
    }

    /// `worker` can be looked at: its link is up, and no task moves from or to it.
    pub fn look_free(&self, worker: WorkerId) -> bool {
        self.workers.iter().any(|w| w.id == worker && w.link == Link::Up) && !self.worker_moves(worker)
    }

    /// The shell looked: the commit its worktree is at now, here, and the one its change is from; or why not.
    pub(super) fn looked(&mut self, task: TaskId, look: Result<(String, Option<String>), String>) {
        if self.tasks.get(task).is_none_or(|task| task.machine.is_none()) {
            return;
        }
        let held = self.looks.entry(task).or_default();
        let (head, base) = match look {
            Ok((head, base)) if commit_id(&head) => (head, base.filter(|base| commit_id(base))),
            Ok(_) => return,
            Err(why) => return held.why = Some(why),
        };
        held.why = None;
        let asked: Vec<String> = base.into_iter().chain(crate::review::bases(None)).collect();
        let last = held.next.as_ref().unwrap_or(&held.shown);
        if last.head.as_ref() == Some(&head) && last.asked == asked && last.listing != Listing::Unread {
            return;
        }
        self.change_asks += 1;
        // Its commits stay till they are read again.
        let commits = held.shown.commits.clone();
        let (listing, asking) = (Listing::Reading, self.change_asks);
        held.next = Some(Change { listing, asked, head: Some(head), asking, commits, ..Change::default() }.into());
    }

    /// The machine's change the shell is to read.
    pub(super) fn look_read(&self) -> Option<(&str, &Change)> {
        let id = self.code_away()?;
        Some((self.task_worktree(id)?, self.looks.get(&id)?.next.as_deref()?))
    }

    /// The look on show (`look_read`), its change read from `asked` to `head`: listed, it shows.
    pub(super) fn look_listed(&mut self, asked: &[String], head: Option<&str>, listing: Listing) {
        let of = |look: &&mut Look| look.next.as_ref().is_some_and(|c| c.asked == asked && c.head.as_deref() == head);
        let Some(look) = self.code_away().and_then(|id| self.looks.get_mut(&id)).filter(of) else { return };
        let Some(mut change) = look.next.take() else { return };
        Arc::make_mut(&mut change).list(listing);
        look.shown = change;
    }

    /// Why nothing of the machine shows yet, or what shows is old.
    pub fn look_says(&self) -> Option<String> {
        let id = self.code_away()?;
        let task = self.tasks.get(id)?;
        let name = self.machine_of(task).unwrap_or("its machine");
        let worker = self.workers.iter().find(|w| Some(w.id) == task.machine);
        let look = self.looks.get(&id);
        let old = look.is_some_and(|look| !matches!(look.shown.listing, Listing::Unlisted));
        let asked = self.look_asked();
        let why = match look.and_then(|look| look.why.as_deref()) {
            _ if self.machine_of(task).is_none() => "remote workers are off".to_string(),
            _ if worker.is_none() => "it is not paired any more".to_string(),
            _ if asked.is_none() => "its agent has not run there yet".to_string(),
            _ if worker.is_some_and(|w| w.link != Link::Up) => format!("{name} is not connected"),
            Some(why) => why.to_string(),
            None if old => return None,
            None => return Some(format!("Getting its changes from {name}…")),
        };
        Some(if old { format!("As last seen: {why}") } else { format!("No changes from {name}: {why}") })
    }

    /// After every step: the looks of tasks gone, or no longer on a machine, are dropped.
    pub(super) fn settle_looks(&mut self) {
        let tasks = &self.tasks;
        self.looks.retain(|id, _| tasks.get(*id).is_some_and(|task| task.machine.is_some()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::returning::tests::there;
    use crate::model::side_rail::Act;
    use crate::model::{Action, Origin};
    use crate::review::{File, Status};

    const HERE: &str = "/code/app";

    fn file(path: &str, added: u32) -> File {
        File {
            path: path.into(),
            from: None,
            status: Status::Modified,
            added,
            removed: 1,
            commits: 0,
            seen: added.to_string(),
            binary: false,
            kept: false,
        }
    }

    fn act(m: &mut Model, act: Act, origin: Origin) {
        m.update(Action::SideRail(act).sent_by(origin));
    }

    fn looked(m: &mut Model, id: TaskId, look: Result<(char, char), &str>) {
        let of = |c: char| c.to_string().repeat(40);
        let look = look.map(|(at, from)| (of(at), Some(of(from)))).map_err(String::from);
        act(m, Act::Looked { task: id, look }, Origin::System);
    }

    /// The shell reads what is asked that ends at `head` (none: the checkout here).
    fn read(m: &mut Model, head: Option<char>, files: Vec<File>) {
        let head = head.map(|c| c.to_string().repeat(40));
        let asks = m.changes_asks().into_iter().find(|(root, change)| *root == HERE && change.head == head);
        let (_, change) = asks.expect("asked");
        let (asked, base) = (change.asked.clone(), change.asked.first().cloned());
        let read = Action::ReviewListed { root: HERE.into(), asked, base, files: Some(files), cut: false, head };
        m.update(read.sent_by(Origin::System));
    }

    fn files(m: &Model) -> Vec<&str> {
        m.rail_files().into_iter().map(|file| file.path.as_str()).collect()
    }

    fn open() -> (Model, TaskId) {
        let (mut m, _, id) = there();
        m.features = m.features.clone().with(Feature::SideRail, true);
        m.update(Action::TaskTalk { id }.sent_by(Origin::User));
        act(&mut m, Act::Code, Origin::User);
        assert_eq!((m.code_open(), m.code_away()), (true, Some(id)));
        (m, id)
    }

    /// Its machine's files alone show, the button's count of them; the checkout's here never.
    #[test]
    fn the_code_view_of_a_machines_task_is_its_worktree_there() {
        let (mut m, id) = open();
        read(&mut m, None, vec![file("here.rs", 900)]);
        assert!(files(&m).is_empty());
        assert_eq!((m.code_button().unwrap().lines, m.rail_local_asked()), (None, None));
        assert!(m.look_says().unwrap().contains("Getting"));
        looked(&mut m, id, Ok(('a', 'b')));
        assert!(files(&m).is_empty(), "read first");
        read(&mut m, Some('a'), vec![file("a.rs", 3), file("b.rs", 4)]);
        assert_eq!((files(&m), m.code_button().unwrap().lines), (vec!["a.rs", "b.rs"], Some((7, 2))));
        assert_eq!(m.look_says(), None);
        m.update(Action::CityDiff { at: At::Rail, id: "a.rs".into(), hunk: None }.sent_by(Origin::User));
        let base = m.rail_reads().unwrap().base;
        assert_eq!((base.root.as_str(), base.head, base.base), (HERE, Some("a".repeat(40)), "b".repeat(40)));

        // Looked at again: what shows stays till the new one is read, and the same again is nothing new.
        looked(&mut m, id, Ok(('c', 'b')));
        assert_eq!(files(&m), ["a.rs", "b.rs"]);
        read(&mut m, Some('c'), vec![file("a.rs", 9)]);
        assert_eq!(m.rail_reads().unwrap().base.head, Some("c".repeat(40)), "the open diff follows");
        let asks = m.change_asks;
        looked(&mut m, id, Ok(('c', 'b')));
        assert_eq!(m.change_asks, asks);

        // A comment on it is on it still, whatever it is at.
        let base = m.comment_place(super::super::rail_review::RAIL).unwrap().base;
        looked(&mut m, id, Ok(('d', 'b')));
        read(&mut m, Some('d'), vec![]);
        assert_eq!(m.comment_place(super::super::rail_review::RAIL).unwrap().base, base);
        assert!(!base.unwrap().contains(&"c".repeat(7)));
        assert_eq!(m.rail_reads().unwrap().base.head, Some("d".repeat(40)), "changed no more: as it is there");
        looked(&mut m, id, Ok(('e', 'b')));
        read(&mut m, Some('e'), vec![file("a.rs", 9)]);

        // It fails: the last one stays, and says it is old.
        looked(&mut m, id, Err("it did not answer"));
        assert_eq!(files(&m), ["a.rs"]);
        assert_eq!(m.look_says().unwrap(), "As last seen: it did not answer");
        m.workers.clear();
        assert_eq!(m.look_says().unwrap(), "As last seen: it is not paired any more");
    }

    /// Another checkout picked there is that one; its task here again, so is the checkout.
    #[test]
    fn what_is_not_the_machines_is_read_here() {
        let (mut m, id) = open();
        looked(&mut m, id, Ok(('a', 'b')));
        read(&mut m, Some('a'), vec![file("a.rs", 3)]);
        m.update(Action::CityDiff { at: At::Rail, id: "a.rs".into(), hunk: None }.sent_by(Origin::User));
        assert!(m.rail_diff().is_some());
        read(&mut m, None, vec![file("here.rs", 1)]);
        // Its folder opened in the workspace by hand.
        let tab = m.active;
        m.tabs[tab].folder = Some(HERE.into());
        assert_eq!((m.code_away(), files(&m)), (None, vec!["here.rs"]));
        m.tabs[tab].folder = None;
        assert_eq!(files(&m), ["a.rs"]);
        m.tasks.set_machine(id, None);
        m.update(Action::FillEnded);
        assert_eq!((m.code_away(), files(&m), m.looks.len()), (None, vec!["here.rs"], 0));
        assert!(m.rail_diff().is_none(), "a diff of the machine's is not the checkout's");
        looked(&mut m, id, Ok(('a', 'b')));
        assert!(m.looks.is_empty());
    }

    /// The shell looks while its machine is linked and nothing moves; only the shell says what it saw.
    #[test]
    fn a_look_waits_for_a_move() {
        let (mut m, id) = open();
        let now = |m: &Model| m.look_asked().map(|of| of.now);
        assert_eq!(now(&m), Some(Now { free: true, busy: false, open: true }));
        m.update(Action::TaskBack { task: id }.sent_by(Origin::User));
        assert_eq!(now(&m).map(|now| now.free), Some(false));
        let look = Ok(("a".repeat(40), None));
        act(&mut m, Act::Looked { task: id, look }, Origin::Socket);
        assert!(m.looks.is_empty());
    }
}
