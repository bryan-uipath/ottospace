//! The Routines section (`routines` flag, `docs/ai/routines.md`): each routine file in
//! `<home>/routines`, as the shell last read it (`ottospace-routines`). A routine is an agent and a
//! trigger, in ottobot's skill format. Listed only: nothing here starts a run yet.

use serde::Serialize;

/// The most routines listed, and the most files that did not read: a folder is input.
pub const MAX_ROUTINES: usize = 200;
/// The longest name or reason kept, in characters.
const MAX_TEXT: usize = 200;

/// What fires a routine.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Trigger {
    /// A cron pattern, in local time: `30 7 * * *`.
    Cron { pattern: String },
    /// ottobot's `event` (a script it writes checks it) or `watch` (an agent checks it), every
    /// `every_ms`. Listed, not run by ottospace yet.
    Event { watch: bool, every_ms: u64 },
}

/// One routine file that read.
#[derive(Clone, Debug, PartialEq)]
pub struct Routine {
    /// Its frontmatter's `name`, else the file's name without `.md`. Each listed once.
    pub name: String,
    /// The file, as a path inside the routines folder: `superfans/ci.md`.
    pub file: String,
    pub trigger: Trigger,
    /// The next fire after the read, ms since 1970 (the shell's clock, local time). None: an
    /// event trigger, or a pattern that never fires again.
    pub next_fire: Option<u64>,
    /// `model`, as written: one or a list, `runner/model@effort` or an alias. Not resolved yet.
    pub model: Option<String>,
    /// `permission_mode`, if the file names one. None: the runner asks, as for any task.
    pub permission: Option<String>,
}

/// A file in the folder that is no routine it could list, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Broken {
    pub file: String,
    pub why: String,
}

/// The section's list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Routines {
    /// There is a routines folder (the user's ottospace folder): the section shows (flag on).
    pub on: bool,
    pub listed: Vec<Routine>,
    pub broken: Vec<Broken>,
}

/// A row of the section, in its order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry<'a> {
    Broken(&'a Broken),
    Routine(&'a Routine),
}

/// A row as the state gives it: never a name, a file or a model.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    /// `cron`, `event`, `watch`, or `broken`.
    pub kind: &'static str,
    pub next_fire: Option<u64>,
    /// It runs with `bypassPermissions`: no prompt stops it.
    pub bypass: bool,
}

/// The mode that asks nothing: shown on its row.
pub(crate) const BYPASS: &str = "bypassPermissions";

impl Routines {
    /// A read of the folder: at most `MAX_ROUTINES` of each; a second file of a name is broken.
    pub fn set(&mut self, mut listed: Vec<Routine>, mut broken: Vec<Broken>) {
        for routine in &mut listed {
            routine.name = clean(&routine.name);
        }
        let mut seen = std::collections::BTreeSet::new();
        listed.retain(|routine| {
            let first = seen.insert(routine.name.to_lowercase());
            if !first {
                broken.push(Broken {
                    file: routine.file.clone(),
                    why: format!("another file is named {}", routine.name),
                });
            }
            first
        });
        listed.truncate(MAX_ROUTINES);
        broken.truncate(MAX_ROUTINES);
        for file in &mut broken {
            file.why = clean(&file.why);
        }
        (self.listed, self.broken) = (listed, broken);
    }

    /// The section's rows: files that did not read first (they need the user), then the soonest
    /// to fire; event triggers and patterns that never fire again last. By name on a tie.
    pub fn ordered(&self) -> Vec<Entry<'_>> {
        let mut broken: Vec<&Broken> = self.broken.iter().collect();
        broken.sort_by(|a, b| a.file.cmp(&b.file));
        let mut listed: Vec<&Routine> = self.listed.iter().collect();
        // Crons by next fire, then events, then crons that never fire again.
        let rank = |r: &Routine| match (&r.trigger, r.next_fire) {
            (Trigger::Cron { .. }, Some(_)) => 0,
            (Trigger::Event { .. }, _) => 1,
            (Trigger::Cron { .. }, None) => 2,
        };
        listed.sort_by_key(|r| (rank(r), r.next_fire, r.name.to_lowercase()));
        broken.into_iter().map(Entry::Broken).chain(listed.into_iter().map(Entry::Routine)).collect()
    }

    pub fn rows(&self) -> Vec<Row> {
        let row = |entry: Entry| match entry {
            Entry::Broken(_) => Row { kind: "broken", next_fire: None, bypass: false },
            Entry::Routine(r) => Row {
                kind: match r.trigger {
                    Trigger::Cron { .. } => "cron",
                    Trigger::Event { watch: false, .. } => "event",
                    Trigger::Event { watch: true, .. } => "watch",
                },
                next_fire: r.next_fire,
                bypass: r.bypasses(),
            },
        };
        self.ordered().into_iter().map(row).collect()
    }
}

impl Routine {
    pub fn bypasses(&self) -> bool {
        self.permission.as_deref() == Some(BYPASS)
    }

    /// What its row says of when it fires: `in 3h`, `event every 30m`, `never again`.
    pub fn when(&self, now: u64) -> String {
        match (&self.trigger, self.next_fire) {
            // Past while the section was closed: the next read moves it on.
            (Trigger::Cron { .. }, Some(at)) if at <= now => "due".into(),
            (Trigger::Cron { .. }, Some(at)) => format!("in {}", span(at - now)),
            (Trigger::Cron { .. }, None) => "never again".into(),
            (Trigger::Event { watch, every_ms }, _) => {
                let every = span(*every_ms);
                format!("{} every {every}", if *watch { "watch" } else { "event" })
            }
        }
    }
}

/// A span as a row says it: `40s`, `12m`, `3h`, `2d`.
fn span(ms: u64) -> String {
    match ms {
        ..60_000 => format!("{}s", ms / 1000),
        _ => crate::tasks::age(0, ms),
    }
}

/// Text read from a file, for a row: no control characters, at most `MAX_TEXT`.
fn clean(text: &str) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    crate::ax::truncate(text.trim(), MAX_TEXT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cron(name: &str, next_fire: Option<u64>) -> Routine {
        let trigger = Trigger::Cron { pattern: "0 7 * * *".into() };
        Routine { name: name.into(), file: format!("{name}.md"), trigger, next_fire, model: None, permission: None }
    }

    fn event(name: &str) -> Routine {
        Routine { trigger: Trigger::Event { watch: false, every_ms: 1_800_000 }, ..cron(name, None) }
    }

    fn names(routines: &Routines) -> Vec<String> {
        let name = |entry: Entry| match entry {
            Entry::Broken(b) => format!("!{}", b.file),
            Entry::Routine(r) => r.name.clone(),
        };
        routines.ordered().into_iter().map(name).collect()
    }

    #[test]
    fn broken_files_come_first_then_the_soonest_to_fire_then_events() {
        let mut routines = Routines { on: true, ..Routines::default() };
        let listed =
            vec![event("b-watch"), cron("late", Some(90)), cron("gone", None), cron("soon", Some(10)), event("a")];
        let broken = vec![Broken { file: "z.md".into(), why: "no trigger".into() }];
        routines.set(listed, broken);
        assert_eq!(names(&routines), ["!z.md", "soon", "late", "a", "b-watch", "gone"]);
        let kinds: Vec<&str> = routines.rows().iter().map(|r| r.kind).collect();
        assert_eq!(kinds, ["broken", "cron", "cron", "event", "event", "cron"]);
    }

    #[test]
    fn a_second_file_of_a_name_is_broken_and_text_is_cleaned() {
        let mut routines = Routines::default();
        let mut again = cron("CI", Some(5));
        again.file = "other/ci.md".into();
        let mut spaced = cron(" ab ", None);
        spaced.file = "spaced.md".into();
        routines.set(vec![cron("ci", Some(1)), again, cron("a\u{7}b", None), spaced], Vec::new());
        assert_eq!(routines.listed.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["ci", "ab"]);
        let broken: Vec<&str> = routines.broken.iter().map(|b| b.why.as_str()).collect();
        assert_eq!(broken, ["another file is named CI", "another file is named ab"]);
    }

    #[test]
    fn a_row_says_when_it_fires_and_whether_it_asks() {
        let mut routine = cron("ci", Some(3 * 3_600_000));
        assert_eq!(routine.when(0), "in 3h");
        assert_eq!(cron("x", None).when(0), "never again");
        assert_eq!(event("e").when(0), "event every 30m");
        assert_eq!(cron("soon", Some(10_000)).when(0), "in 10s");
        assert_eq!(cron("late", Some(10_000)).when(10_000), "due");
        let quick = Routine { trigger: Trigger::Event { watch: false, every_ms: 30_000 }, ..event("q") };
        assert_eq!(quick.when(0), "event every 30s");
        assert!(!routine.bypasses());
        routine.permission = Some(BYPASS.into());
        let routines = Routines { on: true, listed: vec![routine], broken: Vec::new() };
        assert_eq!(routines.rows(), [Row { kind: "cron", next_fire: Some(3 * 3_600_000), bypass: true }]);
    }

    #[test]
    fn the_section_shows_only_with_a_folder_and_the_flag_on() {
        use crate::features::{Feature, Features};
        use crate::list::ListRow;
        use crate::model::{Action, Model, Origin, Section};
        let mut m = Model::default();
        let open = Action::ToggleSection { section: Section::Routines };
        m.update(open.clone());
        assert!(!m.sections().contains(&Section::Routines) && m.sidebar.is_none());
        let set = |listed, broken| Action::SetRoutines { on: true, listed, broken }.sent_by(Origin::System);
        let broken = vec![Broken { file: "x.md".into(), why: "no trigger".into() }];
        m.update(set(vec![cron("late", Some(9)), cron("soon", Some(1))], broken));
        m.update(open.clone());
        assert_eq!(m.sidebar, Some(Section::Routines));
        let rows =
            [ListRow::RoutineFile("x.md".into()), ListRow::Routine("soon".into()), ListRow::Routine("late".into())];
        assert_eq!(m.list_rows(), rows);
        // ↵ starts nothing yet.
        m.update(Action::ListMove { delta: 1 });
        assert_eq!(m.update(Action::ListChoose { axis: crate::Axis::Right }), []);
        // The folder gone: the section closes.
        m.update(Action::SetRoutines { on: false, listed: Vec::new(), broken: Vec::new() }.sent_by(Origin::System));
        assert!(m.sidebar.is_none() && !m.sections().contains(&Section::Routines));
        // The flag off: no cell.
        m.update(set(Vec::new(), Vec::new()));
        let off = Features::all().with(Feature::Routines, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        m.update(open);
        assert!(!m.sections().contains(&Section::Routines) && m.sidebar.is_none());
    }
}
