//! `GET routines` of remote devices' dev transport: the Routines section's rows, as the app last
//! read its folders. Read-only: a device arms, runs or pauses none. Never a file, model or body.

use serde::Serialize;

use super::Model;
use crate::features::Feature;
use crate::routines::{Entry, Row, Trigger};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RemoteRoutines {
    /// The `routines` flag is on and its folder read: else `routines` is empty.
    pub on: bool,
    /// Pause all: none fires by itself.
    pub paused: bool,
    /// In the section's order: by repository, then next fire.
    pub routines: Vec<RoutineRow>,
    /// Files in the folders that are no routine it could list.
    pub broken: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RoutineRow {
    /// As its row draws it: `ci`, its repository beside it.
    pub name: String,
    /// Its repository's name, as `GET tasks` names it in `repos`. Null: a global one.
    pub repo: Option<String>,
    /// Its section group, counted in order: two repositories of one name are two groups.
    pub group: usize,
    /// A cron trigger's pattern, in the Mac's local time: `30 7 * * *`.
    pub schedule: Option<String>,
    /// As the state's row: kind, next fire, bypass, armed, missed, its latest run.
    #[serde(flatten)]
    pub row: Row,
}

impl Model {
    pub fn remote_routines(&self) -> RemoteRoutines {
        let on = self.features.on(Feature::Routines) && self.routines.on();
        if !on {
            return RemoteRoutines { on, paused: self.routines.paused, routines: Vec::new(), broken: 0 };
        }
        let rows = self.routines.rows(|name| self.routine_run_of(name));
        let (mut routines, mut last, mut group) = (Vec::new(), None, 0);
        for (entry, row) in self.routines.ordered().into_iter().zip(rows) {
            if last != Some(entry.repo()) {
                group += usize::from(last.is_some());
                last = Some(entry.repo());
            }
            let Entry::Routine(r) = entry else { continue };
            let schedule = match &r.trigger {
                Trigger::Cron { pattern } => Some(pattern.clone()),
                Trigger::Event { .. } => None,
            };
            let repo = r.repo.as_deref().map(crate::repos::name_of);
            routines.push(RoutineRow { name: r.label().to_string(), repo, group, schedule, row });
        }
        RemoteRoutines { on, paused: self.routines.paused, routines, broken: self.routines.broken.len() }
    }

    /// A device read the routines within `FOLLOW_MS`: their folder is read as with the section
    /// open. Never with `remote` or `routines` off.
    pub fn remote_routines_followed(&self) -> bool {
        self.features.on(Feature::Remote)
            && self.features.on(Feature::Routines)
            && self.remote_routines_at.is_some_and(|at| self.now.saturating_sub(at) < super::remote_city::FOLLOW_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::remote::{Grants, refusal};
    use crate::model::remote_city::FOLLOW_MS;
    use crate::model::{Action, Origin};
    use crate::routines::{Armed, Broken, Routine};
    use crate::tasks::State;

    fn routine(name: &str, repo: Option<&str>, trigger: Trigger, next_fire: Option<u64>) -> Routine {
        // `Routines::set` names a repository's by its path: `/code/app/ci`.
        Routine {
            name: name.into(),
            file: format!("/r/{name}.md"),
            repo: repo.map(str::to_string),
            own: false,
            trigger,
            last_due: None,
            next_fire,
            model: Some("codex/gpt-6-astra".into()),
            agent: None,
            permission: None,
            body: "Made up.".into(),
            hash: "h1".into(),
        }
    }

    fn listed() -> Model {
        let mut m = Model::default();
        let cron = |p: &str| Trigger::Cron { pattern: p.into() };
        let listed = vec![
            routine("digest", None, cron("30 7 * * *"), Some(2_000)),
            routine("ci", Some("/code/app"), cron("0 * * * *"), Some(1_000)),
            routine("inbox", None, Trigger::Event { watch: true, every_ms: 60_000 }, None),
        ];
        let broken = vec![Broken { file: "/r/bad.md".into(), why: "no frontmatter".into(), repo: None }];
        m.update(Action::SetRoutines { dir: Some("/r".into()), listed, broken }.sent_by(Origin::System));
        m
    }

    #[test]
    fn a_device_reads_each_routine_its_schedule_arm_and_run_never_its_file() {
        let mut m = listed();
        m.update(Action::RoutineArm { name: "digest".into(), on: true }.sent_by(Origin::User));
        let view = m.remote_routines();
        assert!(view.on && !view.paused && view.broken == 1);
        let names: Vec<(&str, Option<&str>)> =
            view.routines.iter().map(|r| (r.name.as_str(), r.repo.as_deref())).collect();
        // Global ones first (by next fire, events after), then each repository's, named by its label.
        assert_eq!(names, [("digest", None), ("inbox", None), ("ci", Some("app"))]);
        let digest = &view.routines[0];
        assert_eq!(
            (digest.row.kind, digest.schedule.as_deref(), digest.row.armed),
            ("cron", Some("30 7 * * *"), Armed::On)
        );
        assert_eq!((view.routines[1].row.kind, view.routines[1].schedule.as_deref()), ("watch", None));
        assert_eq!(view.routines[2].row.armed, Armed::Off);
        assert_eq!(view.routines.iter().map(|r| r.group).collect::<Vec<_>>(), [0, 0, 1]);
        // Its latest run, once one is filed.
        m.update(Action::RoutineRun { name: "digest".into() }.sent_by(Origin::User));
        let run = m.remote_routines().routines[0].row.run.clone().expect("a run");
        assert_eq!((run.state, run.level), (State::Captured, None));
        // Never the file, its model or its body.
        let json = serde_json::to_string(&m.remote_routines()).unwrap();
        assert!(!json.contains("/r/") && !json.contains("astra") && !json.contains("Made up"), "{json}");
    }

    #[test]
    fn a_devices_read_has_the_folder_read_while_it_follows() {
        const READ: Grants = Grants { read: true, answer: false, start: false, control: false };
        let mut m = listed();
        let follow = Action::RemoteRoutines;
        assert_eq!(refusal(&follow, Origin::Remote(READ)), None);
        assert!(refusal(&follow, Origin::Remote(Grants::default())).is_some());
        assert!(refusal(&follow, Origin::Socket).is_some());
        assert!(!m.remote_routines_followed());
        m.update(follow.clone().sent_by(Origin::Remote(READ)));
        assert!(m.remote_routines_followed());
        // Past `FOLLOW_MS` with no read: let go.
        m.now += FOLLOW_MS;
        assert!(!m.remote_routines_followed());
        // `remote` or `routines` off: nothing is read for a device.
        m.update(follow.sent_by(Origin::Remote(READ)));
        let off = |m: &mut Model, f| {
            m.update(
                Action::SetFeatures { features: crate::features::Features::all().with(f, false) }
                    .sent_by(Origin::System),
            )
        };
        off(&mut m, Feature::Routines);
        assert!(!m.remote_routines_followed());
        off(&mut m, Feature::Remote);
        assert!(!m.remote_routines_followed());
    }

    #[test]
    fn two_repositories_of_one_name_are_two_groups() {
        let mut m = Model::default();
        let cron = Trigger::Cron { pattern: "0 * * * *".into() };
        let listed = vec![
            routine("ci", Some("/work/app"), cron.clone(), Some(1_000)),
            routine("ci", Some("/home/app"), cron, Some(1_000)),
        ];
        m.update(Action::SetRoutines { dir: Some("/r".into()), listed, broken: Vec::new() }.sent_by(Origin::System));
        let rows = m.remote_routines().routines;
        let seen: Vec<(Option<&str>, usize)> = rows.iter().map(|r| (r.repo.as_deref(), r.group)).collect();
        assert_eq!(seen, [(Some("app"), 0), (Some("app"), 1)]);
    }

    #[test]
    fn with_the_flag_off_or_no_folder_a_device_reads_none() {
        let mut m = listed();
        m.update(
            Action::SetFeatures { features: crate::features::Features::all().with(Feature::Routines, false) }
                .sent_by(Origin::System),
        );
        let view = m.remote_routines();
        assert!(!view.on && view.routines.is_empty() && view.broken == 0);
        let mut m = listed();
        m.update(Action::SetRoutines { dir: None, listed: Vec::new(), broken: Vec::new() }.sent_by(Origin::System));
        assert!(!m.remote_routines().on);
    }

    #[test]
    fn the_routines_topic_moves_when_a_row_does() {
        let mut m = listed();
        let topic = |m: &Model| m.remote_digest().into_iter().find(|(t, _)| t == "routines").map(|(_, v)| v);
        let before = topic(&m).expect("a topic");
        m.update(Action::RoutineArm { name: "digest".into(), on: true }.sent_by(Origin::User));
        assert_ne!(topic(&m), Some(before));
    }
}
