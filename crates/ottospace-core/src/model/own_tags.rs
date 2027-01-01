//! Names for `#` and `^` that the user's `config.ts` gives (`tags` in `taloplex.ts`), beside the notes' own projects. What a tag
//! does is Taloplex's: the new-task box, Tasks, the week's focus and what an agent is told ask here for a name, whoever gave it
//! (`Model::tagged`). A list is read by itself, one short run of bun at a time (`Effect::ConfigTsTagsRead`), once the user lets
//! it (`own_status::Allowed`); its last answer is kept, so names are there at a start before bun runs. Names, titles and
//! folders are the user's words: never in the state, nor offered to a client. Design: `docs/ai/config-ts/projects.md`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::config_ts::{Status, Step};
use super::{Effect, Model, Section};
use crate::ax::truncate;
use crate::features::Feature;
use crate::spoken::one_line;
use crate::viewer::sound;

/// The most lists, and names of one.
const MOST: usize = 8;
const MOST_TAGS: usize = 500;
const TITLE: usize = 80;
const NAME: usize = 100;
/// A tag's title, link, or a fact of its `about`; and the most of each.
const TEXT: usize = 300;
const MOST_TEXTS: usize = 20;
const FAILED: usize = 300;

/// What a list's names are typed after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mark {
    /// What a task is part of: one a task.
    #[default]
    #[serde(rename = "#")]
    PartOf,
    /// What it points at, e.g. a ticket: many a task.
    #[serde(rename = "^")]
    PointsAt,
}

/// A list as registered.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct OwnTags {
    pub title: String,
    #[serde(default)]
    pub mark: Mark,
    /// It gives a task's agent more about a name (`tag_context`).
    #[serde(default)]
    pub context: bool,
    /// In ms, from the end of one read to the next.
    pub every: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub text: String,
    #[serde(default)]
    pub open: String,
}

/// A name as its list gave it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tag {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// For `#`, `area` or a project; for `^` any word, e.g. `ticket`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub links: Vec<Link>,
    pub about: BTreeMap<String, String>,
}

impl Tag {
    pub(crate) fn area(&self) -> bool {
        self.kind.as_deref() == Some("area")
    }
}

/// What a list last gave, as kept for the next start: its title, its mark and its tags.
pub type Kept = (String, Mark, Vec<Tag>);

/// A name a task can be tagged with, whoever gave it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tagged<'a> {
    pub(crate) title: &'a str,
    pub(crate) area: bool,
    /// Its folder, or the file it is.
    pub(crate) path: Option<&'a str>,
    pub(crate) note: Option<&'a str>,
    pub(crate) links: Vec<&'a str>,
}

impl<'a> From<&'a Tag> for Tagged<'a> {
    fn from(tag: &'a Tag) -> Self {
        Self {
            title: tag.title.as_deref().unwrap_or(&tag.name),
            area: tag.area(),
            path: tag.folder.as_deref().or(tag.note.as_deref()),
            note: tag.note.as_deref(),
            links: tag.links.iter().map(|link| link.text.as_str()).collect(),
        }
    }
}

#[derive(Debug, PartialEq)]
struct Held {
    title: String,
    mark: Mark,
    /// The text it was last read of, and the one `tags` are of: a read that fails leaves them.
    hash: String,
    given: String,
    tags: Vec<Tag>,
    /// When the last read ended (ms); 0: none in this run of Taloplex.
    ended: u64,
    failed: bool,
}

#[derive(Debug, Default)]
pub(crate) struct OwnTagLists {
    /// In the file's order.
    held: Vec<Held>,
    /// The read that goes on, of this list and text: one at a time.
    asked: Option<(String, String)>,
}

/// `all` as kept: the first `MOST`.
pub(super) fn registered(all: Vec<OwnTags>) -> Vec<OwnTags> {
    let kept = |own: OwnTags| OwnTags {
        title: truncate(&one_line(&own.title), TITLE),
        every: own.every.clamp(super::own_status::LEAST_EVERY, super::own_status::MOST_EVERY),
        ..own
    };
    all.into_iter().take(MOST).map(kept).collect()
}

/// What a run gave, or was kept, as used: names on one line, sound paths, each text cut.
fn cleaned(tags: Vec<Tag>) -> Vec<Tag> {
    let text = |text: &str| truncate(&one_line(text), TEXT);
    let named = |tag: &Tag| tag.name == one_line(&tag.name) && !tag.name.is_empty() && tag.name.chars().count() <= NAME;
    let kept = |tag: Tag| Tag {
        title: tag.title.map(|title| text(&title)).filter(|title| !title.is_empty()),
        kind: tag.kind.map(|kind| text(&kind)).filter(|kind| !kind.is_empty()),
        folder: tag.folder.filter(|path| sound(path)),
        note: tag.note.filter(|path| sound(path)),
        links: tag
            .links
            .iter()
            .take(MOST_TEXTS)
            .map(|link| Link { text: text(&link.text), open: text(&link.open) })
            .collect(),
        about: tag.about.iter().take(MOST_TEXTS).map(|(key, value)| (text(key), text(value))).collect(),
        ..tag
    };
    tags.into_iter().filter(named).take(MOST_TAGS).map(kept).collect()
}

impl Model {
    /// The tags for `mark` the user's `config.ts` gives, each with its list's title, in its order; of two of one name, both.
    pub(crate) fn tags_of(&self, mark: Mark) -> impl Iterator<Item = (&str, &Tag)> {
        let on = self.features.on(Feature::ConfigTs) && self.config_ts_status() == Status::On;
        let held = self.own_tags.held.iter().filter(move |held| on && held.mark == mark);
        held.flat_map(|held| held.tags.iter().map(|tag| (held.title.as_str(), tag)))
    }

    /// Those for `#`.
    pub(crate) fn tags_given(&self) -> impl Iterator<Item = &Tag> {
        self.tags_of(Mark::PartOf).map(|(_, tag)| tag)
    }

    /// The one of them called `name`, in any case, but for a name the notes have: theirs is first.
    pub(crate) fn tag_given(&self, name: &str) -> Option<&Tag> {
        let same = name.to_lowercase();
        self.tags_given().find(|tag| tag.name.to_lowercase() == same).filter(|_| self.project_named(name).is_none())
    }

    /// `tags_given` that a name finds (`tag_given`): each name once, none of the notes'.
    pub(crate) fn tags_added(&self) -> impl Iterator<Item = &Tag> {
        // Nothing is listed where nothing is given, as for most.
        let any = self.tags_given().next().is_some();
        let notes = self.projects.listed.iter().chain(&self.projects.areas).filter(|_| any);
        let mut seen: BTreeSet<String> =
            notes.map(|project| crate::focus::project_name(&project.path).to_lowercase()).collect();
        self.tags_given().filter(move |tag| seen.insert(tag.name.to_lowercase()))
    }

    /// What the name `name` stands for, in any case.
    pub(crate) fn tagged(&self, name: &str) -> Option<Tagged<'_>> {
        match self.project_named(name) {
            Some(project) => Some(Tagged {
                title: &project.title,
                area: self.is_area(project),
                path: Some(&project.path),
                note: project.note.as_deref(),
                links: project.front.links.iter().map(|link| link.text.as_str()).collect(),
            }),
            None => self.tag_given(name).map(Tagged::from),
        }
    }

    fn tags_wait(&self, own: &OwnTags) -> bool {
        !self.config_ts.items.lets(&tags_title(&own.title))
    }

    /// The lists that wait for the user's yes.
    pub fn tag_lists_waiting(&self) -> usize {
        self.config_ts_tags().iter().filter(|own| self.tags_wait(own)).count()
    }

    /// Each list's: whether it waits, was read in this run, and failed the last time. No name.
    pub fn tag_lists(&self) -> Vec<(bool, bool, bool)> {
        let held = |own: &OwnTags| self.own_tags.held.iter().find(|held| held.title == own.title);
        let all = self.config_ts_tags().iter();
        all.map(|own| {
            let (read, failed) = held(own).map_or((false, false), |held| (held.ended > 0, held.failed));
            (self.tags_wait(own), read, failed)
        })
        .collect()
    }

    /// What the text on gives leave to: with its items (`items_settle_yes`).
    pub(super) fn tag_ids(&self) -> impl Iterator<Item = String> + '_ {
        self.config_ts_tags().iter().map(|own| tags_title(&own.title))
    }

    /// A list of the names for `mark` is on show: the box, and for `#` Tasks or the week's focus.
    fn names_show(&self, mark: Mark) -> bool {
        let tasks = || self.sidebar() == Some(Section::Tasks) || self.focus_edit.is_some();
        self.compose.is_some() || mark == Mark::PartOf && tasks()
    }

    /// The list to read next and when; 0: at once. One not read of this text yet is due whatever shows, as a task that
    /// starts is told of its project.
    pub fn tags_next(&self, now: u64) -> Option<(u64, &str)> {
        if self.own_tags.asked.is_some() || self.config_ts_pending() || !self.features.on(Feature::ConfigTs) {
            return None;
        }
        let at = |own: &OwnTags| match self.own_tags.held.iter().find(|held| held.title == own.title) {
            // Ended later than now: the clock was put back.
            Some(held) if Some(&held.hash) == self.config_ts.on.as_ref() && (1..=now).contains(&held.ended) => {
                self.names_show(own.mark).then(|| held.ended + self.own_every(own.every))
            }
            _ => Some(0),
        };
        let all = self.config_ts_tags().iter().filter(|own| !self.tags_wait(own));
        all.filter_map(|own| Some((at(own)?, own.title.as_str()))).min_by_key(|(at, _)| *at)
    }

    pub(super) fn tags_step(&mut self, step: Step, effects: &mut Vec<Effect>) {
        match step {
            // As Taloplex starts, before the text on has run.
            Step::TagsKept { hash, lists } => {
                if self.config_ts_pending()
                    && self.config_ts.on.as_ref() == Some(&hash)
                    && self.own_tags.held.is_empty()
                {
                    let held = |(title, mark, tags)| Held {
                        title,
                        mark,
                        hash: hash.clone(),
                        given: hash.clone(),
                        tags: cleaned(tags),
                        ended: 0,
                        failed: false,
                    };
                    self.own_tags.held = lists.into_iter().take(MOST).map(held).collect();
                }
            }
            Step::TagsRead { title } => {
                let found = self.config_ts_tags().iter().any(|own| own.title == title && !self.tags_wait(own));
                let Some(hash) = self.config_ts.on.clone().filter(|_| found && self.own_tags.asked.is_none()) else {
                    return;
                };
                self.own_tags.asked = Some((title.clone(), hash.clone()));
                effects.push(Effect::ConfigTsTagsRead { hash, title });
            }
            Step::TagsSaid { now, said } => {
                let Some((title, hash)) = self.own_tags.asked.take() else { return };
                // Of another text by now, or no longer there: dropped, and read again.
                let there = self.config_ts_tags().iter().find(|own| own.title == title);
                let Some(mark) = there.filter(|_| self.config_ts.on.as_ref() == Some(&hash)).map(|own| own.mark) else {
                    return;
                };
                let at = self.own_tags.held.iter().position(|held| held.title == title).unwrap_or_else(|| {
                    let none = Held {
                        title: title.clone(),
                        mark,
                        hash: String::new(),
                        given: String::new(),
                        tags: vec![],
                        ended: 0,
                        failed: false,
                    };
                    self.own_tags.held.push(none);
                    self.own_tags.held.len() - 1
                });
                let held = &mut self.own_tags.held[at];
                (held.hash, held.ended) = (hash.clone(), now);
                match said {
                    Ok(tags) => {
                        let tags = cleaned(tags);
                        held.failed = false;
                        if held.given != hash || held.tags != tags {
                            (held.given, held.tags) = (hash.clone(), tags);
                            let of = self.own_tags.held.iter().filter(|held| held.given == hash);
                            let lists = of.map(|held| (held.title.clone(), held.mark, held.tags.clone())).collect();
                            effects.push(Effect::ConfigTsTagsKeep { hash, lists });
                        }
                    }
                    // Said once: the names it gave before stay.
                    Err(why) if !std::mem::replace(&mut held.failed, true) => {
                        let text = format!("The tags “{title}” failed: {}", truncate(&one_line(&why), FAILED));
                        effects.push(Effect::ConfigTsFailed { title: Some(tags_title(&title)), text });
                    }
                    Err(_) => {}
                }
            }
            _ => {}
        }
    }

    /// After what is registered changed: the lists no longer there, or for another mark now, go; the rest are in the file's
    /// order.
    pub(super) fn tags_settle(&mut self) {
        if self.config_ts_pending() {
            return;
        }
        let all: Vec<(String, Mark)> = self.config_ts_tags().iter().map(|own| (own.title.clone(), own.mark)).collect();
        let at = |held: &Held| all.iter().position(|(title, mark)| *title == held.title && *mark == held.mark);
        self.own_tags.held.retain(|held| at(held).is_some());
        self.own_tags.held.sort_by_key(at);
    }
}

/// What a list is known by where commands and status items are too: none of theirs has a line's end.
pub fn tags_title(title: &str) -> String {
    format!("tags\n{title}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::config_ts::Registered;
    use crate::model::own_status::Allowed;
    use crate::model::{Action, Origin};
    use crate::note_front::Front;
    use crate::projects::Project;

    fn step(m: &mut Model, step: Step) -> Vec<Effect> {
        m.update(Action::ConfigTs(step).sent_by(Origin::System))
    }

    fn list(title: &str) -> OwnTags {
        OwnTags { title: title.into(), mark: Mark::PartOf, context: false, every: 10_000 }
    }

    fn tag(name: &str) -> Tag {
        Tag { name: name.into(), ..Tag::default() }
    }

    fn read(m: &mut Model, hash: &str, items: Allowed) {
        let hash = Some(hash.to_string());
        step(m, Step::Read { file: hash.clone(), on: hash, reloads: true, saved: false, items });
    }

    fn ran(m: &mut Model, hash: &str, lists: &[&str]) {
        let said = Ok(Registered { tags: lists.iter().map(|title| list(title)).collect(), ..Registered::default() });
        step(m, Step::Ran { hash: hash.into(), said, taken: vec![] });
    }

    fn save(m: &mut Model, hash: &str, lists: &[&str]) {
        let (on, items) = (m.config_ts.on.clone(), m.config_ts.items.clone());
        step(m, Step::Read { file: Some(hash.into()), on, reloads: true, saved: true, items });
        let said = Ok(Registered { tags: lists.iter().map(|title| list(title)).collect(), ..Registered::default() });
        step(m, Step::Tried { hash: hash.into(), said, taken: vec![] });
    }

    /// On, with `lists`, each let run.
    fn on(lists: &[&str]) -> Model {
        let mut m = Model::default();
        m.features = m.features.with(Feature::ConfigTs, true);
        read(&mut m, "a", Allowed::All);
        ran(&mut m, "a", lists);
        m
    }

    fn says(m: &mut Model, now: u64, said: Result<Vec<Tag>, &str>) -> Vec<Effect> {
        let title = m.tags_next(now).expect("one is due").1.to_string();
        assert_eq!(step(m, Step::TagsRead { title: title.clone() }).len(), 1, "{title}");
        step(m, Step::TagsSaid { now, said: said.map_err(String::from) })
    }

    fn names(m: &Model) -> Vec<String> {
        m.project_names().into_iter().map(|row| row.name).collect()
    }

    fn notes(m: &mut Model, listed: Vec<Project>, areas: Vec<Project>) {
        m.update(Action::SetProjects { unread: false, on: true, listed, areas, ideas: None }.sent_by(Origin::System));
    }

    fn folder(kind: &str, name: &str, title: &str) -> Project {
        let path = format!("/notes/{kind}/{name}");
        let front = Front { due: Some(20_834), ..Front::default() };
        Project { front, note: Some(format!("{path}/README.md")), title: title.into(), modified: 0, path }
    }

    #[test]
    fn a_list_for_another_mark_now_keeps_none_of_its_names() {
        let mut m = on(&["Work"]);
        says(&mut m, 1, Ok(vec![tag("atlas")]));
        read(&mut m, "b", Allowed::All);
        let tags = vec![OwnTags { mark: Mark::PointsAt, ..list("Work") }];
        step(
            &mut m,
            Step::Ran { hash: "b".into(), said: Ok(Registered { tags, ..Registered::default() }), taken: vec![] },
        );
        says(&mut m, 2, Err("no answer"));
        assert_eq!((m.tags_of(Mark::PartOf).count(), m.tags_of(Mark::PointsAt).count()), (0, 0));
    }

    fn write_task(m: &mut Model, line: &str) -> crate::tasks::TaskId {
        let before: Vec<_> = m.tasks.list.iter().map(|task| task.id).collect();
        m.update(Action::OpenCompose { text: line.into() });
        m.update(Action::ComposePick { mark: '>', name: None });
        let told = format!("{:?} {:?}", m.compose_plan(), m.compose_choices().map(|choices| choices.place));
        assert!(!told.contains("/n") && !told.contains("/w"), "the state gives no path of a tag: {told}");
        m.update(Action::ComposeSubmit { open: true });
        m.tasks.list.iter().map(|task| task.id).find(|id| !before.contains(id)).expect("written")
    }

    /// The same names from the notes and from `config.ts`: all that a tag does is the same.
    #[test]
    fn a_tag_does_the_same_whoever_gives_it() {
        let given = |kind: &str, name: &str, title: &str| {
            let of = folder(kind, name, title);
            let kind = Some(if kind == "areas" { "area" } else { "project" }.into());
            let about = BTreeMap::from([("due".to_string(), crate::note_front::iso(20_834))]);
            Tag { title: Some(of.title), kind, folder: Some(of.path), note: of.note, about, ..tag(name) }
        };
        let mut from_notes = on(&[]);
        let areas = vec![folder("areas", "home", "The home")];
        notes(&mut from_notes, vec![folder("projects", "atlas", "The atlas")], areas);
        let mut from_file = on(&["Mine"]);
        says(&mut from_file, 1, Ok(vec![given("projects", "atlas", "The atlas"), given("areas", "home", "The home")]));
        let all = [&mut from_notes, &mut from_file].map(|m| {
            m.update(Action::SetWeek { week: "2027-W01".into() }.sent_by(Origin::System));
            m.update(Action::FocusEditOpen);
            let focus = (m.focus_edit.as_ref().map(|edit| edit.count), m.focus_row(0));
            m.update(Action::FocusEditToggle { row: Some(0) });
            m.update(Action::FocusEditSave { at: 7 });
            m.update(Action::OpenCompose { text: "Fix it #At".into() });
            let menu = m.dropdown();
            let told = (serde_json::to_string(&m.dropdown_told()).unwrap(), m.project_told(Some("atlas".into())));
            // The list, then the box.
            m.update(Action::ComposeEscape);
            m.update(Action::ComposeEscape);
            assert!(m.compose_line().is_none());
            let names = names(m);
            let (one, home) = (write_task(m, "Fix it #atlas"), write_task(m, "Paint it #HOME"));
            let agents = [one, home].map(|id| (m.project_line(id), m.project_view(id), m.notes_dir(id)));
            let area = m.focus.area_of(Some("Atlas"), None);
            let mut projects = serde_json::to_value(m.projects_told()).unwrap();
            // A note's facts are beside its name; a list's are its own.
            for project in projects.as_array_mut().unwrap() {
                let due = project.as_object_mut().unwrap().remove("about").map(|about| about["due"].clone());
                due.into_iter().for_each(|due| project["due"] = due);
            }
            (focus, menu, told, names, agents, area, projects)
        });
        let [notes, file] = &all;
        assert_eq!(notes, file);
        assert_eq!(
            (&file.0, &file.3),
            (&(Some(1), Some(("The atlas".into(), true))), &vec!["atlas".into(), "home".into()])
        );
        assert!(!file.2.0.contains("atlas") && file.2.1.is_none(), "a client is told no name: {:?}", file.2);
        assert_eq!(file.4[0].2.as_deref(), Some("/notes/projects/atlas"));
        assert!(file.4[1].0.as_ref().is_some_and(|line| line.contains("/notes/areas/home/README.md")), "{:?}", file.4);
    }

    #[test]
    fn a_name_of_the_notes_is_theirs_then_the_first_lists() {
        let mut m = on(&["One", "Two"]);
        notes(&mut m, vec![folder("projects", "atlas", "The notes'")], vec![]);
        let titled = |name: &str, title: &str| Tag { title: Some(title.into()), ..tag(name) };
        says(&mut m, 5, Ok(vec![titled("Atlas", "One's"), titled("beacon", "One's")]));
        says(&mut m, 5, Ok(vec![titled("BEACON", "Two's"), titled("cobalt", "Two's")]));
        let title = |name: &str| m.tagged(name).map(|tag| tag.title.to_string());
        assert_eq!(
            ["ATLAS", "Beacon", "cobalt", "dune"].map(title),
            [Some("The notes'".into()), Some("One's".into()), Some("Two's".into()), None]
        );
        assert_eq!(names(&m), ["atlas", "beacon", "cobalt"]);
        assert_eq!(m.projects_told().len(), 3);
    }

    #[test]
    fn a_task_works_in_its_tags_folder_or_beside_its_note_and_a_bare_name_says_nothing() {
        let mut m = on(&["Mine"]);
        let noted = Tag { note: Some("/n/beacon.md".into()), ..tag("beacon") };
        says(&mut m, 5, Ok(vec![Tag { folder: Some("/w/atlas".into()), ..tag("atlas") }, noted, tag("cobalt")]));
        let of = ["A #atlas", "B #beacon", "C #cobalt"].map(|line| write_task(&mut m, line));
        let at = of.map(|id| (m.notes_dir(id), m.project_line(id).is_some()));
        assert_eq!(at, [(Some("/w/atlas".into()), true), (Some("/n".into()), true), (None, false)]);
        let told = serde_json::to_value(m.projects_told()).unwrap();
        assert_eq!(
            told,
            serde_json::json!([{ "name": "atlas", "note": "/w/atlas" }, { "name": "beacon", "note": "/n/beacon.md" }, { "name": "cobalt" }])
        );
    }

    #[test]
    fn the_last_answer_is_there_at_a_start_before_bun_and_of_that_text_alone() {
        let kept = |hash: &str| Step::TagsKept {
            hash: hash.into(),
            lists: vec![("Mine".into(), Mark::PartOf, vec![tag("atlas")])],
        };
        let start = |hash: &str| {
            let mut m = Model::default();
            m.features = m.features.with(Feature::ConfigTs, true);
            read(&mut m, "a", Allowed::These(vec![tags_title("Mine")]));
            step(&mut m, kept(hash));
            m
        };
        assert_eq!(names(&start("b")), [""; 0], "of another text");
        let mut m = start("a");
        assert_eq!((names(&m), m.tags_next(9)), (vec!["atlas".to_string()], None));
        ran(&mut m, "a", &["Mine"]);
        assert_eq!((names(&m), m.tags_next(9)), (vec!["atlas".to_string()], Some((0, "Mine"))), "read once anyway");
        assert_eq!(says(&mut m, 9, Ok(vec![tag("atlas")])), [], "kept already");
        // The flag off, or the file: no name of it.
        m.features = m.features.with(Feature::ConfigTs, false);
        assert_eq!((names(&m), m.tags_next(99_999)), (vec![], None));
        m.features = m.features.with(Feature::ConfigTs, true);
        m.update(Action::ConfigTs(Step::Toggle).sent_by(Origin::User));
        assert_eq!((names(&m), m.tag_lists()), (vec![], vec![]));
    }

    #[test]
    fn it_is_read_at_once_then_only_while_names_show() {
        let mut m = on(&["Mine"]);
        assert_eq!(m.tags_next(5), Some((0, "Mine")));
        let keeps = Effect::ConfigTsTagsKeep {
            hash: "a".into(),
            lists: vec![("Mine".into(), Mark::PartOf, vec![tag("atlas")])],
        };
        assert_eq!(says(&mut m, 5, Ok(vec![tag("atlas")])), [keeps]);
        assert_eq!(m.tags_next(99_999), None, "no name shows");
        m.update(Action::OpenCompose { text: String::new() });
        assert_eq!(m.tags_next(99_999), Some((10_005, "Mine")));
        assert_eq!(says(&mut m, 99_999, Ok(vec![tag("atlas")])), [], "the same is not kept again");
        step(&mut m, Step::TagsRead { title: "Mine".into() });
        assert_eq!(m.tags_next(999_999), None, "one at a time");
    }

    #[test]
    fn a_failure_is_said_once_and_the_names_stay() {
        let mut m = on(&["Mine"]);
        says(&mut m, 5, Ok(vec![tag("atlas")]));
        m.update(Action::OpenCompose { text: String::new() });
        let said = says(&mut m, 20_000, Err("line 3:\nno"));
        assert!(
            matches!(&said[..], [Effect::ConfigTsFailed { text, .. }] if text == "The tags “Mine” failed: line 3: no"),
            "{said:?}"
        );
        assert_eq!(says(&mut m, 40_000, Err("no")), []);
        assert_eq!((names(&m), m.tag_lists()), (vec!["atlas".to_string()], vec![(false, true, true)]));
        says(&mut m, 60_000, Ok(vec![tag("atlas")]));
        assert_eq!(says(&mut m, 80_000, Err("no")).len(), 1, "anew, once it was right between");
    }

    #[test]
    fn one_a_save_adds_waits_and_those_before_keep_their_names_meanwhile() {
        let mut m = on(&["Mine"]);
        says(&mut m, 5, Ok(vec![tag("atlas")]));
        // A read of the text before is late.
        m.update(Action::OpenCompose { text: String::new() });
        step(&mut m, Step::TagsRead { title: "Mine".into() });
        save(&mut m, "b", &["New", "Mine"]);
        assert_eq!(names(&m), ["atlas"]);
        assert_eq!(step(&mut m, Step::TagsSaid { now: 9, said: Ok(vec![tag("late")]) }), []);
        assert_eq!((names(&m), m.tags_next(9)), (vec!["atlas".to_string()], Some((0, "Mine"))), "read of the new text");
        assert_eq!(m.tag_lists_waiting(), 1);
        assert_eq!(step(&mut m, Step::TagsRead { title: "New".into() }), [], "it waits");
        let card = m.config_ts_reloaded().unwrap().0.text;
        assert_eq!(card, "config.ts reloaded: turn it off and on for its new tags; added “New”");
        save(&mut m, "c", &["New"]);
        assert_eq!(names(&m), [""; 0], "gone from the file");
    }

    #[test]
    fn a_failed_read_of_a_new_text_keeps_no_names_as_that_texts() {
        let mut m = on(&["One", "Two"]);
        says(&mut m, 5, Ok(vec![tag("atlas")]));
        says(&mut m, 5, Ok(vec![tag("beacon")]));
        save(&mut m, "b", &["One", "Two"]);
        says(&mut m, 9, Err("no"));
        let lists = vec![("Two".to_string(), Mark::PartOf, vec![tag("cobalt")])];
        assert_eq!(says(&mut m, 9, Ok(vec![tag("cobalt")])), [Effect::ConfigTsTagsKeep { hash: "b".into(), lists }]);
        assert_eq!(names(&m), ["atlas", "cobalt"], "up until it is read");
    }

    #[test]
    fn what_a_list_gives_is_cut_and_a_name_no_line_holds_is_left_out() {
        let bad = [tag(""), tag("two\nlines"), tag(&"x".repeat(NAME + 1))];
        let odd = Tag {
            title: Some(" A\nB ".into()),
            folder: Some("w".into()),
            note: Some("/a\n".into()),
            ..tag("Q4 plans")
        };
        let kept = cleaned(bad.into_iter().chain([odd]).collect());
        assert_eq!(kept, [Tag { title: Some("A B".into()), ..tag("Q4 plans") }]);
        let mut m = on(&["Mine"]);
        says(&mut m, 5, Ok(kept));
        m.update(Action::OpenCompose { text: "#Q".into() });
        assert!(m.dropdown().is_none_or(|menu| menu.rows.is_empty()), "no `#` can carry it");
        assert_eq!(names(&m), ["Q4 plans"], "a picker can");
    }
}
