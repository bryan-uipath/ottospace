//! The week's focus in the model: the week the shell says it is, and the
//! editor the user sets it with by hand (⌘P › This Week's Focus…): the Projects entries, up to
//! four ticked. The rules: `crate::focus`.

use serde::Serialize;

use super::own_tags::{TagKind, Tagged};
use super::{Action, Effect, Model};
use crate::focus::{Area, MAX_AREAS, SetBy, project_name};
use crate::tasks::TaskId;

/// Why a client's step on the focus editor is refused: the week's focus is the user's.
pub const USERS_ALONE: &str = "only the user sets the week's focus";
/// Why a client may not say what week it is.
pub const SHELLS_ALONE: &str = "only Taloplex says what week it is";

/// A row of the editor: a Projects entry (its path), or an area that is no entry's (a name an
/// earlier build's proposal brought), kept as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Project(String),
    /// A project `config.ts` gives, by its name.
    Tag(String),
    Kept(Area),
}

impl Row {
    /// An entry's name, by which an area links it.
    fn name(&self) -> Option<&str> {
        match self {
            Self::Project(path) => Some(project_name(path)),
            Self::Tag(name) => Some(name),
            Self::Kept(_) => None,
        }
    }
}

fn links(area: &Area, name: &str) -> bool {
    area.projects.iter().any(|linked| linked.eq_ignore_ascii_case(name))
}

/// The editor while it is open. In the state: how many rows, which are ticked, the cursor;
/// never a project's title or path, nor an area's name.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Edit {
    #[serde(skip)]
    pub rows: Vec<Row>,
    pub count: usize,
    pub ticked: Vec<usize>,
    pub cursor: usize,
}

impl Model {
    pub(super) fn focus_act(&mut self, action: Action, effects: &mut Vec<Effect>) {
        match action {
            Action::SetWeek { week } if crate::focus::valid_week(&week) => self.focus.week = week,
            Action::RestoreFocus { kept } => self.focus.restore(kept),
            Action::FocusEditOpen => self.focus_edit = Some(self.focus_editor(self.focus.areas())),
            Action::SettingPropose { task, key, value, why, current, now } => {
                let refused = self.setting_refusal(task, &key, &value, now).is_some();
                self.setting_asks.attempt(now);
                if !refused {
                    self.setting_asks.propose(task, &key, &value, &why, current.as_deref());
                }
            }
            // Only while its row is on show, at the revision named.
            Action::SettingAccept { revision } if self.setting_row_on_show(revision) => {
                if let Some(p) = self.setting_asks.take(revision) {
                    effects.push(Effect::WriteSetting { key: p.key, value: p.value });
                    self.end_snooze(&crate::talk::Subject::Task(p.task));
                }
            }
            Action::SettingDecline { revision } if self.setting_row_on_show(revision) => {
                if let Some(p) = self.setting_asks.take(revision) {
                    self.end_snooze(&crate::talk::Subject::Task(p.task));
                }
            }
            Action::FocusEditClose => self.focus_edit = None,
            Action::FocusEditMove { delta } => {
                if let Some(edit) = self.focus_edit.as_mut().filter(|edit| edit.count > 0) {
                    let at = edit.cursor as i64 + i64::from(delta);
                    edit.cursor = at.clamp(0, edit.count as i64 - 1) as usize;
                }
            }
            Action::FocusEditToggle { row } => {
                if let Some(edit) = self.focus_edit.as_mut() {
                    let row = row.unwrap_or(edit.cursor);
                    match edit.ticked.iter().position(|r| *r == row) {
                        Some(at) => {
                            edit.ticked.remove(at);
                        }
                        // A fifth is not ticked: four areas at most.
                        None if row < edit.count && edit.ticked.len() < MAX_AREAS => edit.ticked.push(row),
                        None => {}
                    }
                }
            }
            Action::FocusEditSave { at } => {
                let Some(edit) = self.focus_edit.take() else { return };
                let mut ticked = edit.ticked.clone();
                ticked.sort_unstable();
                let seed = self.focus.areas().to_vec();
                let mut areas: Vec<Area> =
                    ticked.iter().filter_map(|r| self.edit_area(edit.rows.get(*r)?, &seed)).collect();
                // The seed's areas keep their order; new ones follow.
                areas.sort_by_key(|a| seed.iter().position(|s| s == a).unwrap_or(usize::MAX));
                if self.focus.set(&areas, SetBy::User, at) {
                    effects.push(Effect::SaveFocus { kept: self.focus.kept() });
                }
            }
            _ => {}
        }
    }

    /// The conversation shown is the one that proposed revision `revision`, its row at the foot.
    pub(crate) fn setting_row_on_show(&self, revision: u32) -> bool {
        self.setting_asks.pending.iter().any(|p| p.revision == revision && self.foot_on_show(p.task))
    }

    /// Why task `task`'s agent may not propose `key` set to `value` now, or `None`.
    pub fn setting_refusal(&self, task: TaskId, key: &str, value: &str, now: u64) -> Option<String> {
        // No open conversation to ask in: nothing waits unseen.
        if !self.tasks.open(task) {
            return Some(format!("no open task {task} to ask the user in"));
        }
        self.setting_asks.refusal(key, value, now)
    }

    /// After every step, while the editor is open: its rows follow the Projects list as it is read
    /// (the folder is read while the editor is open), the user's ticks kept on the rows they ticked.
    pub(super) fn settle_focus_edit(&mut self) {
        // Its task over, a proposal has no conversation to be answered in.
        let tasks = &self.tasks;
        self.setting_asks.pending.retain(|p| tasks.open(p.task));
        self.settle_move_asks();
        self.settle_todo_asks();
        // The palette or the picker over it takes the keys: the editor closes, setting nothing.
        if self.picker.is_some() || self.palette.is_some() {
            self.focus_edit = None;
        }
        let Some(edit) = self.focus_edit.as_ref() else { return };
        let fresh = self.focus_editor(self.focus.areas());
        if fresh.rows == edit.rows {
            return;
        }
        let ticked: Vec<Row> = edit.ticked.iter().filter_map(|r| edit.rows.get(*r).cloned()).collect();
        let cursor = edit.rows.get(edit.cursor).cloned();
        // A row as it is now: the same, or for an area kept as is, the entry that now stands for it.
        let at = |row: &Row| {
            let same = fresh.rows.iter().position(|r| r == row);
            same.or_else(|| match row {
                Row::Kept(area) => fresh.rows.iter().position(|r| r.name().is_some_and(|name| links(area, name))),
                // An entry gone from the folder: the area kept as is that it stood for; or the same name from elsewhere.
                Row::Project(_) | Row::Tag(_) => fresh.rows.iter().position(|r| {
                    let (was, now) = (row.name().unwrap_or_default(), r.name());
                    now.map_or_else(
                        || matches!(r, Row::Kept(area) if links(area, was)),
                        |now| now.eq_ignore_ascii_case(was),
                    )
                }),
            })
        };
        let mut ticked: Vec<usize> = ticked.iter().filter_map(at).collect();
        ticked.sort_unstable();
        ticked.dedup();
        let cursor = cursor.as_ref().and_then(at).unwrap_or(0);
        self.focus_edit = Some(Edit { ticked, cursor, ..fresh });
    }

    /// The editor's rows: the week's areas (`areas`) that no entry stands for, then the Projects entries in
    /// their order; ticked, those areas.
    fn focus_editor(&self, areas: &[Area]) -> Edit {
        let entries = self.projects.ordered().into_iter().map(|p| Row::Project(p.path.clone()));
        // An area is no week's project.
        let given = self.tags_added().filter(|tag| tag.kind == TagKind::Project).map(|tag| Row::Tag(tag.name.clone()));
        let entries: Vec<Row> = entries.chain(given).collect();
        let entry = |area: &Area| entries.iter().position(|row| row.name().is_some_and(|name| links(area, name)));
        // An entry stands for the first area linking it; a second one is kept as is (its own row).
        let mut claimed: Vec<usize> = Vec::new();
        let mut kept: Vec<Row> = Vec::new();
        for a in areas {
            match entry(a) {
                Some(at) if !claimed.contains(&at) => claimed.push(at),
                _ => kept.push(Row::Kept(a.clone())),
            }
        }
        let first = kept.len();
        let mut ticked: Vec<usize> = (0..first.min(MAX_AREAS)).collect();
        for at in claimed.into_iter().map(|at| first + at) {
            if !ticked.contains(&at) && ticked.len() < MAX_AREAS {
                ticked.push(at);
            }
        }
        let rows: Vec<Row> = kept.into_iter().chain(entries).collect();
        Edit { count: rows.len(), rows, ticked, cursor: 0 }
    }

    /// The area a ticked row sets: the seed's own area that links the entry, as it is (its name and
    /// repositories kept); else a new one, named by the entry's title and linked by its name.
    fn edit_area(&self, row: &Row, seed: &[Area]) -> Option<Area> {
        match row {
            Row::Kept(area) => Some(area.clone()),
            Row::Project(_) | Row::Tag(_) => {
                let name = row.name()?;
                if let Some(own) = seed.iter().find(|area| links(area, name)) {
                    return Some(own.clone());
                }
                Some(Area { name: self.focus_title(row)?, projects: vec![name.to_string()], repos: Vec::new() })
            }
        }
    }

    /// A key while the focus editor is open: ↑↓ (J K) move, space ticks, ↵ sets the week's
    /// focus, Esc closes. `None`: not the editor's.
    pub fn focus_edit_key(&self, key: &str, now: u64) -> Option<Action> {
        self.focus_edit.as_ref()?;
        Some(match key {
            "up" | "k" => Action::FocusEditMove { delta: -1 },
            "down" | "j" => Action::FocusEditMove { delta: 1 },
            "space" => Action::FocusEditToggle { row: None },
            "enter" => Action::FocusEditSave { at: now },
            "escape" => Action::FocusEditClose,
            _ => return None,
        })
    }

    /// The words of the editor's row `at` and whether it is an entry, for its view: drawn only.
    pub fn focus_row(&self, at: usize) -> Option<(String, bool)> {
        let row = self.focus_edit.as_ref()?.rows.get(at)?;
        Some((self.focus_title(row)?, !matches!(row, Row::Kept(_))))
    }

    /// An entry's title, as it is now.
    fn focus_title(&self, row: &Row) -> Option<String> {
        match row {
            Row::Kept(area) => Some(area.name.clone()),
            Row::Project(path) => self.projects.listed.iter().find(|p| &p.path == path).map(|p| p.title.clone()),
            Row::Tag(name) => self.tag_given(name).map(|tag| Tagged::from(tag).title.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::focus::{Area, SetBy};
    use crate::model::{Action, Effect, Model, Origin};
    use crate::projects::Project;

    fn projects(m: &mut Model, names: &[&str]) {
        let listed = names
            .iter()
            .map(|n| Project {
                front: Default::default(),
                path: format!("/notes/projects/{n}"),
                title: format!("The {n}"),
                note: None,
                modified: 0,
            })
            .collect();
        m.update(
            Action::SetProjects { unread: false, on: true, listed, areas: Vec::new(), ideas: None }
                .sent_by(Origin::System),
        );
    }

    #[test]
    fn the_user_ticks_up_to_four_projects_and_sets_the_weeks_focus() {
        let mut m = Model::default();
        projects(&mut m, &["atlas", "beacon", "cobalt", "dune", "echo"]);
        m.update(Action::SetWeek { week: "2026-W48".into() }.sent_by(Origin::System));
        // A client neither opens it nor says the week.
        m.update(Action::FocusEditOpen.sent_by(Origin::Socket));
        assert!(m.focus_edit.is_none());
        m.update(Action::SetWeek { week: "2027-W01".into() }.sent_by(Origin::Socket));
        assert_eq!(m.focus.week, "2026-W48");
        m.update(Action::FocusEditOpen);
        assert_eq!(m.focus_edit.as_ref().map(|e| e.count), Some(5));
        for row in 0..5 {
            m.update(Action::FocusEditToggle { row: Some(row) });
        }
        assert_eq!(m.focus_edit.as_ref().map(|e| e.ticked.clone()), Some(vec![0, 1, 2, 3]), "four at most");
        m.update(Action::FocusEditToggle { row: Some(1) });
        let effects = m.update(Action::FocusEditSave { at: 7 });
        let names: Vec<&str> = m.focus.areas().iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["The atlas", "The cobalt", "The dune"]);
        assert_eq!(m.focus.area_of(Some("COBALT"), None), Some(1));
        assert!(effects.contains(&Effect::SaveFocus { kept: m.focus.kept() }));
        assert!(m.focus_edit.is_none());
        // Opened again: ticked as set; an area of no entry kept at the top, ticked.
        let free = Area { name: "Hiring".into(), ..Area::default() };
        let mut areas = m.focus.areas().to_vec();
        areas.insert(0, free);
        m.focus.set(&areas, SetBy::Proposal, 8);
        m.update(Action::FocusEditOpen);
        let edit = m.focus_edit.clone().unwrap();
        assert_eq!((edit.count, edit.ticked.clone()), (6, vec![0, 1, 3, 4]));
        assert_eq!(m.focus_row(0), Some(("Hiring".to_string(), false)));
        m.update(Action::FocusEditClose);
        assert_eq!(m.focus.areas().len(), 4, "closing sets nothing");
    }

    #[test]
    fn rows_read_after_it_opened_keep_the_ticks() {
        let mut m = Model::default();
        m.update(Action::SetWeek { week: "2026-W48".into() }.sent_by(Origin::System));
        projects(&mut m, &["atlas", "beacon"]);
        m.update(Action::FocusEditOpen);
        m.update(Action::FocusEditToggle { row: Some(1) });
        m.update(Action::FocusEditSave { at: 1 });
        // Opened again before the folder is read: the area kept as is, ticked; read, it is its entry.
        m.update(
            Action::SetProjects { unread: false, on: true, listed: Vec::new(), areas: Vec::new(), ideas: None }
                .sent_by(Origin::System),
        );
        m.update(Action::FocusEditOpen);
        assert_eq!(m.focus_edit.as_ref().map(|e| (e.count, e.ticked.clone())), Some((1, vec![0])));
        projects(&mut m, &["atlas", "beacon", "cobalt"]);
        assert_eq!(m.focus_edit.as_ref().map(|e| (e.count, e.ticked.clone())), Some((3, vec![1])));
    }

    /// An open task to propose from: the first, made if there is none.
    fn a_task(m: &mut Model) -> crate::tasks::TaskId {
        if m.tasks.list.is_empty() {
            let (title, state) = ("t".into(), crate::tasks::State::Triaged);
            m.update(Action::TaskAdd { title, priority: 1, state, tab: None, assign: Default::default() });
        }
        m.tasks.list[0].id
    }

    fn propose_setting(m: &mut Model, key: &str, value: &str, now: u64) -> Vec<Effect> {
        let (key, value, why, current) = (key.into(), value.into(), "made-up reason".into(), Some("1".into()));
        let task = a_task(m);
        m.update(Action::SettingPropose { task, key, value, why, current, now }.sent_by(Origin::Socket))
    }

    /// A setting an agent proposes writes nothing until the user's Set it on the revision shown;
    /// Keep as is leaves the file. A client's is refused, and a private key or a wrong value asks nothing.
    #[test]
    fn a_setting_is_written_only_by_the_user_on_the_revision_shown() {
        let mut m = Model::in_workspace();
        assert!(propose_setting(&mut m, "calendar_ics", "\"https://made-up\"", 1).is_empty());
        propose_setting(&mut m, "opacity", "\"high\"", 1);
        propose_setting(&mut m, "opacity", "1", 1);
        assert!(m.setting_asks.pending.is_empty(), "refused, or what the file says already");
        assert!(propose_setting(&mut m, "opacity", "0.8", 2).is_empty(), "nothing written");
        let written = |effects: Vec<Effect>| effects.iter().any(|e| matches!(e, Effect::WriteSetting { .. }));
        assert!(!written(m.update(Action::SettingAccept { revision: 1 })), "its conversation is not on show");
        let task = m.tasks.list[0].id;
        crate::model::tests::started(&mut m, Action::TaskTalk { id: task });
        assert!(!written(m.update(Action::SettingAccept { revision: 1 }.sent_by(Origin::Socket))));
        propose_setting(&mut m, "opacity", "0.9", 3);
        assert!(!written(m.update(Action::SettingAccept { revision: 1 })), "a newer one took its place");
        let effects = m.update(Action::SettingAccept { revision: 2 });
        let want = Effect::WriteSetting { key: "opacity".into(), value: "0.9".into() };
        assert!(effects.contains(&want) && m.setting_asks.pending.is_empty(), "{effects:?}");
        propose_setting(&mut m, "tasks_view", "\"project\"", 4);
        // Its answer ends its task's snooze.
        m.update(Action::RowSnooze { id: task, until: u64::MAX });
        assert!(!written(m.update(Action::SettingDecline { revision: 3 })) && m.setting_asks.pending.is_empty());
        assert_eq!(m.tasks.list[0].snoozed_until(), None);
    }

    #[test]
    fn a_save_keeps_an_areas_own_name_and_links_and_ticks_a_row_once() {
        let mut m = Model::default();
        projects(&mut m, &["atlas", "beacon"]);
        m.update(Action::SetWeek { week: "2026-W48".into() }.sent_by(Origin::System));
        let area = |name: &str, project: &str, repos: Vec<String>| Area {
            name: name.into(),
            projects: vec![project.into()],
            repos,
        };
        let own = area("Hiring push", "atlas", vec!["/code/ats".into()]);
        let areas = [own.clone(), area("B", "beacon", vec![]), area("C", "atlas", vec![])];
        m.focus.set(&areas, SetBy::Proposal, 1);
        // atlas's row stands for the first area of it; the second is its own row.
        m.update(Action::FocusEditOpen);
        assert_eq!(m.focus_edit.as_ref().map(|e| e.ticked.clone()), Some(vec![0, 1, 2]), "each row once");
        m.update(Action::FocusEditSave { at: 2 });
        assert_eq!(m.focus.areas(), &areas, "each area, its own name and links, in its order");
        // The palette over it closes it, setting nothing.
        m.update(Action::FocusEditOpen);
        m.update(Action::PaletteOpen);
        assert!(m.focus_edit.is_none());
    }
}
