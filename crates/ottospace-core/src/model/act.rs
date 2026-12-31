//! The model's side of the ghost cursor (`crate::act`): each pane's last act, from the shell.

use super::{Action, Model};
use crate::Rect;
use crate::act::{self, Act, Place};
use crate::agent_mode::{AppUse, Level};
use crate::features::Feature;

impl Model {
    /// The shell's news of an act; anyone else's is ignored. An act only on a pane at See and act.
    pub(super) fn act_act(&mut self, action: Action) {
        if self.by_user {
            return;
        }
        match action {
            Action::ActStarted { pane, act: id, task, what: kind, right, target, typed, status, at }
                if kind.acts() && self.acts_on(pane) =>
            {
                // An older act told late (its box asked after a newer one's) replaces nothing.
                if self.acts.get(&pane).is_none_or(|last| last.id <= id) {
                    self.act_new(pane, (id, task), (kind, right), (target, typed), status, at);
                }
            }
            Action::ActEnded { pane, act: id, ok, at } => {
                if let Some(act) = self.acts.get_mut(&pane).filter(|act| act.id == id && act.ended.is_none()) {
                    act.end(ok, at);
                }
            }
            Action::ActKept { pane, task, status, at } => {
                if let Some(act) = self.acts.get_mut(&pane).filter(|act| act.task == task) {
                    act.touch(at);
                    if let Some(status) = status {
                        act.said = act::status_line(&status).map(|status| (status, at));
                    }
                }
            }
            _ => {}
        }
    }

    /// `task` used `pane` as a whole at `at` (a read, a wait): its cursor shows it where it is, else at the corner.
    pub(super) fn act_whole(&mut self, pane: super::PaneId, task: crate::tasks::TaskId, what: AppUse, at: u64) {
        // The shell tells of these as they start (`ActStarted`).
        let told = matches!(what, AppUse::Scroll | AppUse::Eval);
        if what.whole() && !told && seen(self.acts.get(&pane), task, at) && self.acts_on(pane) {
            // The last act's number: the next one told is newer.
            let id = self.acts.get(&pane).map_or(0, |last| last.id);
            self.act_new(pane, (id, task), (what, false), (None, None), None, at);
            if let Some(act) = self.acts.get_mut(&pane) {
                act.end(true, at);
            }
        }
    }

    /// `task`'s act number `id` on `pane` takes the cursor, from where it is.
    fn act_new(
        &mut self,
        pane: super::PaneId,
        (id, task): (u64, crate::tasks::TaskId),
        (kind, right): (AppUse, bool),
        (target, typed): (Option<Rect>, Option<String>),
        status: Option<String>,
        at: u64,
    ) {
        let last = self.acts.remove(&pane);
        let hello = self.acts_met.insert((pane, task));
        let act = next(last, hello, (id, task), (kind, right), (target, typed), status, at);
        self.acts.insert(pane, act);
    }

    /// `task`'s use of desktop window `window` in no pane (`WindowUsed`), a read as it starts, an act once done:
    /// its cursor there, as on a pane. Hello at its first there.
    pub(super) fn window_acted(
        &mut self,
        window: u32,
        task: crate::tasks::TaskId,
        what: AppUse,
        (target, typed, status): (Option<Rect>, Option<String>, Option<String>),
        ok: bool,
        at: u64,
    ) {
        // A read right after its act: the act's mark and words stay, as on a pane.
        let last = self.window_acts.get_mut(&window);
        if let Some(last) = last.filter(|last| what.whole() && !seen(Some(&**last), task, at)) {
            return last.touch(at);
        }
        let last = self.window_acts.remove(&window);
        let hello = self.windows_met.insert((window, task));
        let mut act = next(last, hello, (0, task), (what, false), (target, typed), status, at);
        act.end(ok, at);
        self.window_acts.insert(window, act);
    }

    /// `task`'s turn ended well at `at`: its cursor cheers on the pane it last acted on.
    pub(super) fn acts_cheer(&mut self, task: crate::tasks::TaskId, at: u64) {
        if let Some(act) = self
            .acts
            .values_mut()
            .chain(self.window_acts.values_mut())
            .filter(|act| act.task == task)
            .max_by_key(|act| act.used)
        {
            act.cheer(at);
        }
    }

    /// `task`'s agent as its cursor shows it: its saved agent's own `icon:`, if any, and its runner.
    pub fn act_face(&self, task: crate::tasks::TaskId) -> (Option<&str>, Option<crate::runner::RunnerId>) {
        let who = self.tasks.get(task).and_then(|task| task.who()).unwrap_or(self.default_agent());
        // A file named as a runner or a model is no saved agent's (`is_saved`).
        let saved = self.saved_agents.iter().find(|saved| saved.name.eq_ignore_ascii_case(who));
        let saved = saved.filter(|_| self.is_saved(who));
        (saved.and_then(|saved| saved.icon.as_deref()), self.runner_of(&crate::talk::Subject::Task(task)))
    }

    /// Whether a task may act on `pane` now, so its cursor shows there.
    fn acts_on(&self, pane: super::PaneId) -> bool {
        self.agent.panes.get(&pane).is_some_and(|grant| grant.level == Level::Act)
    }

    /// After every step: an act lasts while its pane is at See and act.
    pub(super) fn settle_acts(&mut self) {
        let acts = std::mem::take(&mut self.acts);
        self.acts = acts.into_iter().filter(|(pane, _)| self.acts_on(*pane)).collect();
        let mut met = std::mem::take(&mut self.acts_met);
        met.retain(|(pane, _)| self.pane(*pane).is_some());
        self.acts_met = met;
        // A desktop window's, while it is there and its app at See or more.
        let mut acts = std::mem::take(&mut self.window_acts);
        acts.retain(|id, _| {
            let app = self.desktop.windows.iter().find(|w| w.id == *id).map(|w| w.app.as_str());
            app.is_some_and(|app| self.desktop_level(app) >= Level::See) && self.features.on(Feature::DesktopApps)
        });
        self.window_acts = acts;
        let mut met = std::mem::take(&mut self.windows_met);
        met.retain(|(id, _)| self.desktop.windows.iter().any(|w| w.id == *id));
        self.windows_met = met;
        let taken = self.window_acts.keys().filter(|id| self.user_in(**id) || self.desktop.taken.contains(id));
        self.desktop.taken = taken.copied().collect();
    }
}

/// Whether a use of the whole of what `last` acted on shows now: that act of the same task's (a list's
/// `type`, then `wait`) is seen first.
fn seen(last: Option<&Act>, task: crate::tasks::TaskId, at: u64) -> bool {
    last.is_none_or(|last| {
        last.task != task || last.kind.whole() || last.marked_until().is_none_or(|until| at >= until)
    })
}

/// `task`'s act number `id`, from where the cursor of `last` is. `hello`: its first there.
fn next(
    last: Option<Act>,
    hello: bool,
    (id, task): (u64, crate::tasks::TaskId),
    (kind, right): (AppUse, bool),
    (target, typed): (Option<Rect>, Option<String>),
    status: Option<String>,
    at: u64,
) -> Act {
    let (last, other) = match last {
        Some(last) if last.task == task => {
            let other = last.others(at);
            (Some(last), other)
        }
        other => (None, other.map(|other| (Box::new(Act { other: None, ..other }), at))),
    };
    // From where its task's cursor is: a quick run of acts is one path, never back to the robot.
    let (from, shows) = last.as_ref().map_or_else(|| (vec![(Place::Robot, 1.)], 0.), |last| last.onward(at));
    // Of the whole page: it stays where it is, if it shows.
    let rest = match &last {
        _ if !kind.whole() => Place::Header,
        Some(last) if shows > 0. => last.to(),
        _ => Place::Corner,
    };
    // A reaction still floating floats on, and a status not said again holds.
    let said = match status {
        Some(status) => act::status_line(&status).map(|status| (status, at)),
        None => last.as_ref().and_then(|last| last.said.clone()),
    };
    let left = last.as_ref().and_then(|last| last.leaves_mark(at));
    let stays = last.as_ref().filter(|last| {
        let marks = last.marked_until().is_none_or(|until| at < until);
        marks && kind.whole() && last.mark() == act::Mark::Whole
    });
    let stays = stays.map(|last| (last.from.clone(), last.shows, last.at, last.left));
    let floats = last.map(|last| last.floats).unwrap_or_default();
    let target = act::aimable(target).filter(|_| !kind.whole());
    let typed = typed.as_deref().and_then(act::typed_line);
    let (used, ended) = (at, None);
    let mut act = Act {
        id,
        task,
        kind,
        right,
        target,
        rest,
        at,
        from,
        shows,
        used,
        held: at,
        ended,
        typed,
        said,
        floats,
        left,
        other,
    };
    if hello {
        act.react(act::Float::Hello, at);
    }
    // One read after another: the page's outline stays, not lit anew.
    if let Some((from, shows, at, left)) = stays {
        act = Act { from, shows, at, left, ..act };
    }
    act
}

#[cfg(test)]
mod tests {
    use crate::Rect;
    use crate::act::{Float, LINGER_MS, Mark, Place};
    use crate::agent_mode::{AppUse, Level};
    use crate::model::{Action, Kind, Model, Origin};

    const ZERO: crate::act::Point = crate::act::Point { x: 0., y: 0. };
    const SPOTS: crate::act::Spots = crate::act::Spots { robot: ZERO, header: ZERO, corner: ZERO };
    const BOX: Rect = Rect { x: 1., y: 2., w: 3., h: 4. };

    /// A web page at See and act, its pane.
    fn page() -> (Model, u32) {
        let mut m = Model::default();
        m.update(Action::LinkOpen { url: "https://example.com/a".into(), pane: None, browser: false });
        let pane = m.panes.iter().find(|p| matches!(p.kind, Kind::Web { .. })).map(|p| p.id).unwrap_or_default();
        assert_eq!(m.agent.panes.get(&pane).map(|g| g.level), Some(Level::Act), "at the default");
        (m, pane)
    }

    /// Act number `at` (its time too).
    fn started(pane: u32, at: u64) -> Action {
        Action::ActStarted {
            pane,
            act: at,
            task: 1,
            what: AppUse::Click,
            right: false,
            target: Some(BOX),
            typed: None,
            status: None,
            at,
        }
    }

    #[test]
    fn it_says_hello_once_a_task_and_pane_and_shows_what_was_typed() {
        let (mut m, pane) = page();
        m.update(started(pane, 100).sent_by(Origin::System));
        let hello = m.acts[&pane].floats.clone();
        assert_eq!(hello.first().map(|(float, _)| *float), Some(Float::Hello));
        let typed = Some("Lisbon".to_string());
        let (what, target) = (AppUse::Type, Some(BOX));
        m.update(
            Action::ActStarted { pane, act: 200, task: 1, what, right: false, target, typed, status: None, at: 200 }
                .sent_by(Origin::System),
        );
        assert_eq!((&m.acts[&pane].floats, m.acts[&pane].typed.as_deref()), (&hello, Some("Lisbon")), "it floats on");
        // Off and on again: met already.
        for level in [Level::See, Level::Act] {
            m.update(Action::AgentLevel { pane: Some(pane), level });
        }
        m.update(
            Action::ActStarted {
                pane,
                act: 300,
                task: 2,
                what,
                right: false,
                target,
                typed: None,
                status: None,
                at: 300,
            }
            .sent_by(Origin::System),
        );
        m.update(started(pane, 5_000).sent_by(Origin::System));
        assert_eq!(m.acts[&pane].floats, []);
        // Its turn ended well: cheers; another task's end is nothing to it.
        m.update(Action::ActEnded { pane, act: 5_000, ok: true, at: 5_010 }.sent_by(Origin::System));
        m.acts_cheer(2, 5_400);
        assert_eq!(m.acts[&pane].floats, []);
        m.acts_cheer(1, 5_400);
        assert_eq!(m.acts[&pane].floats, [(Float::Cheers, 5_400)]);
        m.update(Action::Close { pane: Some(pane) });
        assert!(m.acts_met.is_empty());
    }

    #[test]
    fn the_shells_act_is_kept_a_newer_one_replaces_it_and_its_end_ends_only_it() {
        let (mut m, pane) = page();
        m.update(started(pane, 100).sent_by(Origin::System));
        m.update(started(pane, 200).sent_by(Origin::System));
        let act = &m.acts[&pane];
        assert_eq!((act.at, act.from.len()), (200, 2), "from where the last was, on its way");
        // The older act told late replaces nothing; its end is not this one's.
        m.update(started(pane, 100).sent_by(Origin::System));
        assert_eq!(m.acts[&pane].at, 200);
        m.update(Action::ActEnded { pane, act: 100, ok: false, at: 210 }.sent_by(Origin::System));
        assert_eq!(m.acts[&pane].ended, None);
        m.update(Action::ActEnded { pane, act: 200, ok: false, at: 220 }.sent_by(Origin::System));
        assert_eq!(m.acts[&pane].ended, Some((false, 220)));
        let spots = crate::act::Spots { robot: ZERO, header: ZERO, corner: ZERO };
        assert_eq!(crate::act::ghost(&m.acts[&pane], 600, false, spots).and_then(|g| g.mark), Some(Mark::Cross));
    }

    #[test]
    fn its_agents_status_holds_over_its_next_acts_and_a_use_keeps_the_cursor() {
        let (mut m, pane) = page();
        let act = |task, at, status: Option<&str>| {
            let (what, status) = (AppUse::Click, status.map(str::to_string));
            Action::ActStarted { pane, act: at, task, what, right: false, target: Some(BOX), typed: None, status, at }
                .sent_by(Origin::System)
        };
        // Said once, it holds; empty, no more. Another task's cursor says its own.
        for (task, at, status, words) in [
            (1, 100, Some("Filling the form"), Some("Filling the form")),
            (1, 110, None, Some("Filling the form")),
            (1, 120, Some(""), None),
            (1, 130, Some("Sending it"), Some("Sending it")),
            (2, 140, None, None),
        ] {
            m.update(act(task, at, status));
            assert_eq!(m.acts[&pane].said(at), words, "task {task} at {at}");
        }
        m.update(Action::ActEnded { pane, act: 140, ok: true, at: 150 }.sent_by(Origin::System));
        let kept = |task, at| Action::ActKept { pane, task, status: None, at };
        assert_eq!(m.refusal(&kept(2, 200), Origin::Socket), Some(crate::act::SHELLS_ALONE));
        for (task, at, used) in [(1, 3_000, 140), (2, 3_000, 3_000), (2, 3_000 + LINGER_MS, 3_000)] {
            m.update(kept(task, at).sent_by(Origin::System));
            assert_eq!(m.acts[&pane].used, used, "task {task} at {at}");
        }
        let act = &m.acts[&pane];
        assert_eq!(
            (act.target, act.other.as_ref().map(|(other, _)| other.task)),
            (Some(BOX), Some(1)),
            "the other's fades"
        );
        let since = act.at;
        // Still fading over its task's next act, not over a later one.
        for (at, fades) in [(since + 100, true), (since + 1_100, false)] {
            m.update(Action::AppUsed { task: 2, pane, what: AppUse::Read, refused: None, at }.sent_by(Origin::System));
            assert_eq!(m.acts[&pane].other.is_some(), fades, "at {at}");
        }
    }

    /// Of the whole page: the cursor stays where it is; none there, it comes in at the corner.
    #[test]
    fn a_read_marks_the_whole_page_and_moves_no_cursor() {
        let (mut m, pane) = page();
        let used = |what, at| Action::AppUsed { task: 1, pane, what, refused: None, at }.sent_by(Origin::System);
        m.update(used(AppUse::Read, 100));
        let act = &m.acts[&pane];
        assert_eq!((act.to(), act.kind, act.ended), (Place::Corner, AppUse::Read, Some((true, 100))));
        m.update(started(pane, 1_000).sent_by(Origin::System));
        m.update(Action::ActEnded { pane, act: 1_000, ok: true, at: 1_000 }.sent_by(Origin::System));
        m.update(used(AppUse::Wait, 1_100));
        assert_eq!((m.acts[&pane].kind, m.acts[&pane].used), (AppUse::Click, 1_100), "the click is seen first");
        m.update(used(AppUse::Wait, 2_050));
        let act = &m.acts[&pane];
        assert_eq!((act.to(), act.target), (Place::Target(BOX), None), "where it clicked");
        assert!(act.left.is_some_and(|(mark, of, _)| mark == Mark::Ring && of == Some(BOX)), "the ring goes");
        // An act's own use is no mark of the whole; a refused read, none.
        m.update(used(AppUse::Click, 2_100));
        let refused = Some("no".to_string());
        m.update(Action::AppUsed { task: 1, pane, what: AppUse::Read, refused, at: 2_200 }.sent_by(Origin::System));
        assert_eq!(m.acts[&pane].kind, AppUse::Wait);
        // Again while the outline shows: it stays lit.
        let lit = |m: &Model, at| crate::act::ghost(&m.acts[&pane], at, false, SPOTS).map(|g| (g.mark, g.lit, g.left));
        assert_eq!(lit(&m, 2_600), Some((Some(Mark::Whole), 1., None)));
        m.update(used(AppUse::Read, 2_600));
        assert_eq!(lit(&m, 2_600), Some((Some(Mark::Whole), 1., None)));
        // A list's status, said with a use of the whole page; empty: no more.
        for (status, words) in [("Checking", Some("Checking")), ("", None)] {
            let status = Some(status.to_string());
            m.update(Action::ActKept { pane, task: 1, status, at: 2_700 }.sent_by(Origin::System));
            assert_eq!(m.acts[&pane].said(2_700), words);
        }
        // Its cursor gone: the corner again.
        m.update(used(AppUse::Read, 60_000));
        assert_eq!(m.acts[&pane].to(), Place::Corner);
    }

    /// Its runner is its session's, though the default changed since; a file named as a runner gives no icon.
    #[test]
    fn its_face_is_the_agent_that_runs() {
        let mut m = Model::default();
        let saved = |name: &str| crate::agents::Saved {
            icon: Some("🦊".into()),
            ..crate::agents::Saved::new(name.into(), Some("codex"), None, "")
        };
        m.saved_agents = vec![saved("claude"), saved("ana")];
        for agent in ["claude", "ana"] {
            let assign = crate::tasks::Assign { agent: Some(agent.into()), ..Default::default() };
            m.update(Action::TaskAdd {
                title: agent.into(),
                priority: 3,
                state: crate::tasks::State::Running,
                tab: None,
                assign,
            });
        }
        use crate::runner::RunnerId;
        assert_eq!(m.act_face(1), (None, Some(RunnerId::Claude)));
        assert_eq!(m.act_face(2), (Some("🦊"), Some(RunnerId::Codex)));
    }

    #[test]
    fn only_the_shell_shows_an_act_and_only_on_a_pane_at_act() {
        let (mut m, pane) = page();
        assert_eq!(m.refusal(&started(pane, 1), Origin::Socket), Some(crate::act::SHELLS_ALONE));
        m.update(started(pane, 1));
        assert!(m.acts.is_empty(), "the user's hand shows none");
        m.update(
            Action::ActStarted {
                pane,
                act: 9,
                task: 1,
                what: AppUse::Read,
                right: false,
                target: None,
                typed: None,
                status: None,
                at: 1,
            }
            .sent_by(Origin::System),
        );
        assert!(m.acts.is_empty(), "a read is no act");
        m.update(started(pane, 1).sent_by(Origin::System));
        assert!(m.acts.contains_key(&pane));
        // See only: its act goes.
        m.update(Action::AgentLevel { pane: Some(pane), level: Level::See });
        assert!(m.acts.is_empty());
    }
}
