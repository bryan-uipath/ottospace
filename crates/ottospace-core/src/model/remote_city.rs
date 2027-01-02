//! A task's code city as geometry, for a remote device (`GET tasks/<id>/city`): its boxes, not a
//! picture, so a headset draws it in 3D itself. Pure: the shell passes the plan it read (`atlas`);
//! the layout is the city's own (`scene::layout`).

use std::hash::{DefaultHasher, Hash, Hasher};

use serde::Serialize;

use super::Model;
use super::city::At;
use crate::atlas::Atlas;
use crate::features::Feature;
use crate::review::Status;
use crate::scene::{self, Kind};
use crate::space;
use crate::talk::Subject;
use crate::tasks::TaskId;

/// A device's read of a task's city keeps its checkout read this long (ms): a device that follows
/// it reads it again on each change.
pub const FOLLOW_MS: u64 = 10 * 60 * 1000;
/// The most cities followed at once, as the shell keeps that many plans.
const MOST_FOLLOWED: usize = 8;

/// A task's city: its checkout's folders and files as boxes on the plan.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CityView {
    pub task: TaskId,
    /// Its files are read: false while the Mac reads them (`city/<task>` moves when they come).
    pub ready: bool,
    /// The ground, `[width, depth]` in plan units: x across, z into it, y up.
    pub size: [f64; 2],
    /// Folders before what is in them.
    pub boxes: Vec<CityBox>,
}

/// A folder's plinth or a file's building.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CityBox {
    /// Its place in `boxes`: this read's own. `path` is its id for good.
    pub id: usize,
    /// The folder box it stands on; null on the ground.
    pub parent: Option<usize>,
    /// From the checkout's top (`src/main.rs`).
    pub path: String,
    pub folder: bool,
    /// Its footprint, `[x0, z0, x1, z1]`.
    pub rect: [f64; 4],
    /// Where it stands, and how tall it is.
    pub base: f64,
    pub height: f64,
    /// A file's kind (`city_kinds`): `code`, `test`, `docs`, `config`, `data`; none matched: absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    /// An agent is at this file now.
    pub lit: bool,
    /// Its change from the checkout's base: `added`, `modified`, `renamed`; else null.
    pub change: Option<Status>,
}

/// To five places, as `f64`: JSON says `0.18974`, not `f32`'s `0.18974000215530396`; `-0.0` is `0`.
fn round(v: f32) -> f64 {
    (f64::from(v) * 1e5).round() / 1e5 + 0.
}

impl Model {
    /// The files task `task`'s agents are at in checkout `dir`, by label (`Lit::label`): as its
    /// space's city lights them, else (no tab of it) as its own agent's.
    fn remote_city_lit(&self, task: TaskId, dir: &str) -> Vec<&str> {
        self.remote_city_held(task, dir).into_iter().map(|(label, _)| label).collect()
    }

    /// As `remote_city_lit`, each with whether its call runs still.
    fn remote_city_held(&self, task: TaskId, dir: &str) -> Vec<(&str, bool)> {
        let tabs = self.space_tabs(&self.task_space(task)).into_iter().map(|at| self.tabs[at].id);
        let tab = tabs.into_iter().find(|id| self.empty_folder(At::Tab(*id)) == Some(dir));
        if let Some(city) = tab.and_then(|id| self.city_of(At::Tab(id))) {
            return city.lit.iter().map(|lit| (lit.label, lit.running)).collect();
        }
        let chat = self.chat(&Subject::Task(task));
        chat.map(|chat| chat.transcript.files_held(self.now)).unwrap_or_default()
    }

    /// The checkout task `task`'s city is of; none: no such task, or it works in none listed.
    pub fn remote_city_dir(&self, task: TaskId) -> Option<&str> {
        self.task_worktree(task)
    }

    /// Task `task`'s city from `plan`, its checkout's plan (none: not read yet). `None`: no city
    /// (`remote_city_dir`).
    pub fn remote_city(&self, task: TaskId, plan: Option<&Atlas>) -> Option<CityView> {
        let dir = self.remote_city_dir(task)?;
        let Some(plan) = plan else { return Some(CityView { task, ready: false, size: [0., 0.], boxes: Vec::new() }) };
        // Laid out unlit: a lit building is raised for the Mac's camera alone.
        let layout = scene::layout(plan, &[], 1., space::LOWER);
        let blocks = &layout.blocks;
        let size = blocks.first().map_or([0., 0.], |ground| [ground.max[0], ground.max[2]]);
        let changes = self.changes.get(dir).map_or(&[][..], |change| change.files());
        let changed = crate::review::block_changes(plan, blocks, changes);
        // A file in the checkout's root is labelled with its folder's name (`Atlas::labelled`).
        let folder = dir.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
        let lit: Vec<&str> = (self.remote_city_lit(task, dir).into_iter())
            .flat_map(|label| plan.labelled(label, folder).map(|place| place.id.as_str()))
            .collect();
        let mut by_place = vec![None; plan.places.len()];
        for (b, block) in blocks.iter().enumerate() {
            if let Some(i) = block.place.filter(|i| *i < by_place.len()) {
                by_place[i] = Some(b);
            }
        }
        let mut boxes = Vec::new();
        // The folders open round this place: each its depth and its box, if it has one (a folder
        // of one child has none: that child stands in its place).
        let mut open: Vec<(usize, Option<usize>)> = Vec::new();
        for (i, place) in plan.places.iter().enumerate() {
            while open.last().is_some_and(|(depth, _)| *depth >= place.depth) {
                open.pop();
            }
            let parent = open.iter().rev().find_map(|(_, id)| *id);
            let id = by_place[i].map(|b| {
                let block = &blocks[b];
                // A file that shares a folder's name has `/` at the end of its id (`atlas::repo`).
                let path = place.id.strip_suffix('/').unwrap_or(&place.id);
                let kind = (!place.group).then(|| crate::city_kinds::kind(path).map(|k| k.name())).flatten();
                boxes.push(CityBox {
                    id: boxes.len(),
                    parent,
                    path: path.to_string(),
                    folder: place.group,
                    rect: [block.min[0], block.min[2], block.max[0], block.max[2]].map(round),
                    base: round(block.min[1]),
                    height: round(block.max[1] - block.min[1]),
                    kind,
                    lit: !place.group && lit.contains(&place.id.as_str()),
                    // A removed path with a box is a file made again, uncommitted: no change said.
                    change: changed[b].filter(|status| *status != Status::Removed),
                });
                boxes.len() - 1
            });
            if place.group {
                open.push((place.depth, id));
            }
        }
        debug_assert!(blocks.iter().all(|b| b.place.is_some() || b.kind == Kind::Ground));
        Some(CityView { task, ready: true, size: size.map(round), boxes })
    }

    /// What moves task `task`'s city but its plan: its checkout, the files lit and its change.
    /// The shell adds its plan's own (`city/<task>`). `None`: no city.
    pub fn remote_city_mark(&self, task: TaskId) -> Option<(&str, u64)> {
        let dir = self.remote_city_dir(task)?;
        let mut lit = self.remote_city_lit(task, dir);
        lit.sort_unstable();
        let mut hasher = DefaultHasher::new();
        lit.hash(&mut hasher);
        for file in self.changes.get(dir).map_or(&[][..], |change| change.files()) {
            (&file.path, file.status).hash(&mut hasher);
        }
        Some((dir, hasher.finish()))
    }

    /// The checkouts whose city a device follows: read, their change too, as if on show.
    /// None with `remote` off: no listener, nothing read for one.
    pub fn remote_city_dirs(&self) -> Vec<&str> {
        if !self.features.on(Feature::Remote) {
            return Vec::new();
        }
        let recent = self.remote_cities.iter().filter(|(_, at)| self.now.saturating_sub(*at) < FOLLOW_MS);
        let mut dirs: Vec<&str> = recent.filter_map(|(task, _)| self.remote_city_dir(*task)).collect();
        dirs.sort_unstable();
        dirs.dedup();
        dirs
    }

    /// The files lit in followed checkout `dir`, each with whether its call runs still: one lit
    /// anew, or ended, has the shell read the files again, as a city on show.
    pub fn remote_city_asked(&self, dir: &str) -> Vec<(&str, bool)> {
        let recent = self.remote_cities.iter().filter(|(_, at)| self.now.saturating_sub(*at) < FOLLOW_MS);
        let tasks = recent.filter(|(task, _)| self.remote_city_dir(*task) == Some(dir));
        let mut lit: Vec<(&str, bool)> = tasks.flat_map(|(task, _)| self.remote_city_held(*task, dir)).collect();
        lit.sort_unstable();
        lit.dedup();
        lit
    }

    /// A device read task `task`'s city: followed from now, the oldest let go past the most.
    pub(super) fn remote_city_follow(&mut self, task: TaskId) {
        if self.remote_city_dir(task).is_none() {
            return;
        }
        let now = self.now;
        self.remote_cities.retain(|(t, at)| *t != task && now.saturating_sub(*at) < FOLLOW_MS);
        self.remote_cities.push((task, now));
        let over = self.remote_cities.len().saturating_sub(MOST_FOLLOWED);
        self.remote_cities.drain(..over);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Station;
    use crate::model::remote::{Grants, refusal};
    use crate::model::spaces::Owner;
    use crate::model::{Action, Origin};
    use crate::review::File;
    use crate::transcript::{Event, Text};

    const READ: Grants = Grants { read: true, answer: false, start: false, control: false };

    /// Task 1 in the listed checkout `/code/app`, its space left for Home: no city on show.
    fn away() -> Model {
        let mut m = crate::city_replay::Replay::new("/code/app", crate::features::Features::all()).into_model();
        m.update(Action::SpaceOpen { space: Owner::Home });
        m
    }

    fn plan() -> Atlas {
        let files = [("src/main.rs", 40), ("src/ui/a.rs", 10), ("src/ui/b.rs", 10), ("README.md", 5)];
        let files: Vec<(String, u64)> = files.iter().map(|(p, n)| (p.to_string(), *n)).collect();
        crate::atlas::atlas(&crate::atlas::repo(&files))
    }

    fn read_change(m: &mut Model) {
        let asked = m.changes_asked().first().map(|(_, bases, _)| bases.to_vec()).unwrap_or_default();
        let file = |path: &str, status| File {
            path: path.into(),
            from: None,
            status,
            added: 1,
            removed: 0,
            commits: 0,
            seen: String::new(),
            binary: false,
            kept: false,
        };
        let files = vec![file("src/main.rs", Status::Modified), file("README.md", Status::Added)];
        let read = Action::ReviewListed {
            root: "/code/app".into(),
            asked,
            base: Some("main".into()),
            files: Some(files),
            cut: false,
            head: None,
        };
        m.update(read.sent_by(Origin::System));
    }

    #[test]
    fn a_tasks_city_is_its_folders_and_files_as_boxes_lit_and_changed() {
        let mut m = away();
        assert_eq!(m.remote_city(9, Some(&plan())), None, "no such task");
        let waiting = m.remote_city(1, None).expect("task 1's checkout");
        assert!(!waiting.ready && waiting.boxes.is_empty());
        // Its agent reads src/main.rs; its change from its base is read once a device follows it.
        let read = Event::ToolStart {
            id: "r".into(),
            parent: None,
            tool: "Read".into(),
            station: Station::Files,
            label: "src/main.rs".into(),
            detail: Text::default(),
            diff: None,
            gist: None,
        };
        let events = vec![Event::TurnStarted, read];
        m.update(Action::AgentEvents { task: Subject::Task(1), events, at: 5 }.sent_by(Origin::System));
        m.update(Action::RemoteCity { task: 1 }.sent_by(Origin::Remote(READ)));
        read_change(&mut m);

        let city = m.remote_city(1, Some(&plan())).unwrap();
        assert!(city.ready && city.size[0] > city.size[1], "{city:?}");
        let by = |path: &str| city.boxes.iter().find(|b| b.path == path).unwrap_or_else(|| panic!("{path}: {city:?}"));
        let (src, ui, main) = (by("src"), by("src/ui"), by("src/main.rs"));
        assert!(src.folder && src.parent.is_none() && src.kind.is_none());
        assert_eq!((ui.parent, by("src/ui/a.rs").parent), (Some(src.id), Some(ui.id)));
        assert_eq!(
            (main.parent, main.kind, main.lit, main.change),
            (Some(src.id), Some("code"), true, Some(Status::Modified))
        );
        let readme = by("README.md");
        assert_eq!(
            (readme.parent, readme.kind, readme.lit, readme.change),
            (None, Some("docs"), false, Some(Status::Added))
        );
        // A building stands on its folder, inside its footprint.
        assert!(main.base >= src.base + src.height - 1e-4 && main.height > 0.);
        let inside = |a: &CityBox, b: &CityBox| a.rect[0] >= b.rect[0] && a.rect[2] <= b.rect[2];
        assert!(inside(main, src) && inside(ui, src));
        // Parents come first; ids are places in the list.
        assert!(city.boxes.iter().enumerate().all(|(i, b)| b.id == i && b.parent.is_none_or(|p| p < i)));
        let json = serde_json::to_value(&city).unwrap();
        assert_eq!(
            (&json["boxes"][main.id]["change"], &json["boxes"][src.id]["change"]),
            (&"modified".into(), &serde_json::Value::Null)
        );
    }

    #[test]
    fn a_device_follows_a_city_with_read_and_its_mark_moves_with_its_change() {
        let mut m = away();
        assert!(m.remote_city_dirs().is_empty() && m.changes_asked().is_empty(), "no city on show");
        let follow = Action::RemoteCity { task: 1 };
        assert_eq!(refusal(&follow, Origin::Remote(READ)), None);
        assert!(refusal(&follow, Origin::Remote(Grants::default())).is_some());
        assert!(refusal(&follow, Origin::Socket).is_some());
        m.update(follow.clone().sent_by(Origin::Socket));
        assert!(m.remote_city_dirs().is_empty(), "a client's");
        // No such task: nothing followed.
        m.update(Action::RemoteCity { task: 9 }.sent_by(Origin::Remote(READ)));
        assert!(m.remote_city_dirs().is_empty());
        m.update(follow.sent_by(Origin::Remote(READ)));
        assert_eq!(m.remote_city_dirs(), ["/code/app"]);
        assert_eq!(m.changes_asked().first().map(|(dir, ..)| *dir), Some("/code/app"), "its change is asked");
        let before = m.remote_city_mark(1).map(|(dir, mark)| (dir.to_string(), mark));
        let mark = |m: &Model| m.remote_city_mark(1).map(|(dir, mark)| (dir.to_string(), mark));
        assert_eq!(mark(&m), before);
        read_change(&mut m);
        assert!(mark(&m) != before && m.remote_city_mark(9).is_none());
        // `remote` off: nothing is read for a device.
        let on = m.features.clone();
        m.update(Action::SetFeatures { features: Default::default() });
        assert!(m.remote_city_dirs().is_empty());
        m.update(Action::SetFeatures { features: on });
        assert_eq!(m.remote_city_dirs(), ["/code/app"]);
        // Past `FOLLOW_MS` with no read: let go.
        m.now += FOLLOW_MS;
        assert!(m.remote_city_dirs().is_empty());
    }
}
