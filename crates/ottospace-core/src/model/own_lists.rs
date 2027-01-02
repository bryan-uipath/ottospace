//! What `config.ts` lists of the model (`tasks.list`, `repos.list`, ...), in `api.ts`'s words. The shell hides the live passes
//! in it and sends it.

use serde_json::{Value, json};

use super::Model;
use super::config_ts::Ask;
use super::pickers::HERE;
use super::remote::{Card, TaskRow};
use super::remote_agents::AgentRow;
use super::remote_prs::PrRow;
use crate::applets::Refused;
use crate::features::Feature;
use crate::routines::{Entry, Routine, Trigger};
use crate::status_bar::Usage;
use crate::talk::Subject;
use crate::tasks::Group;
use crate::workers::Listed;

impl Model {
    /// The answer to `ask`, as it is `now` (ms), this Mac's load `here` as last read.
    pub fn own_list(&self, ask: &Ask, now: u64, here: &Usage) -> Result<Value, Refused> {
        Ok(match ask {
            Ask::Tasks => self.own_tasks(),
            Ask::Repos => self.repos.iter().map(repo).collect(),
            Ask::Agents => self.remote_agents().iter().map(agent).collect(),
            Ask::Cards => self.remote_cards().iter().map(card).collect(),
            Ask::Machines => {
                // A worker is no machine of yours with `workers` off.
                let most = if self.features.on(Feature::Workers) { usize::MAX } else { 1 };
                self.machines(now, here).iter().take(most).map(machine).collect()
            }
            Ask::Routines(listed) => self.own_routines(listed),
            Ask::Prs => {
                let prs = self.remote_prs();
                let row = |(repo, of): (&crate::repos::Repo, &super::remote_prs::RepoPrs)| {
                    let prs: Value = of.prs.iter().map(pr).collect();
                    json!({ "repo": repo.path, "read": of.read, "prs": prs })
                };
                self.repos.iter().zip(&prs).map(row).collect()
            }
            Ask::Conversation(task) => self.own_conversation(*task).ok_or(Refused::NotFound)?,
            _ => return Err(Refused::Unavailable),
        })
    }

    /// What a device is told of each, its machine and its times: no clock in them, so a row changes only as its task does.
    fn own_tasks(&self) -> Value {
        let row = |row: TaskRow| {
            let task = self.tasks.get(row.id)?;
            // Too short a sleep for Sleeping says when it ends too, as its row does.
            let nap = self.chat(&Subject::Task(row.id)).filter(|_| row.group == Group::Running);
            let nap = nap.and_then(|chat| chat.transcript.sleeping()).map(|wake| wake.at);
            let mut said = json!(row);
            said["machine"] = json!(self.machine_of(task).unwrap_or(HERE));
            said["filed"] = json!(task.created);
            said["started"] = json!(task.started_at);
            said["finished"] = json!(task.finished_at);
            said["wakes"] = json!(task.wakes_in(row.group).or(nap));
            Some(said)
        };
        self.remote_tasks().into_iter().filter_map(row).collect()
    }

    /// In the Routines section's order; a file that is no routine is none.
    fn own_routines(&self, listed: &[Routine]) -> Value {
        // Those the user has, as these files say them: a read of the section's goes by the same rules.
        let mut routines = self.routines.clone();
        // A repository unlisted since the run began has none: they no longer fire.
        let still = |r: &&Routine| r.repo.as_ref().is_none_or(|path| self.repos.iter().any(|repo| repo.path == *path));
        routines.set(listed.iter().filter(still).cloned().collect(), Vec::new());
        let rows = routines.rows(|name| self.routine_run_of(name));
        let row = |(entry, row): (&Entry, crate::routines::Row)| {
            let Entry::Routine(r) = entry else { return None };
            let schedule = match &r.trigger {
                Trigger::Cron { pattern } => Some(pattern),
                Trigger::Event { .. } => None,
            };
            let run = row.run.map(|run| json!({ "task": run.task, "level": run.level }));
            Some(json!({
                "name": r.label(), "repo": r.repo, "kind": row.kind, "schedule": schedule, "nextFire": row.next_fire,
                "armed": row.armed, "paused": routines.paused, "unasked": row.bypass, "missed": row.missed, "run": run,
            }))
        };
        routines.ordered().iter().zip(rows).filter_map(row).collect()
    }
}

fn machine(m: &Listed) -> Value {
    json!({
        "name": m.name, "here": m.here, "os": m.os, "arch": m.arch, "state": m.state, "folders": m.folders,
        "access": m.access, "runners": m.runners, "tasks": m.tasks, "cpu": m.cpu,
        "cores": m.cores, "memory": m.memory, "ram": m.ram, "disk": m.disk, "stopsIn": m.lease_left,
    })
}

fn pr(pr: &PrRow) -> Value {
    json!({
        "number": pr.number, "title": pr.title, "state": pr.state, "draft": pr.draft, "branch": pr.branch, "base": pr.base,
        "checks": pr.checks, "folder": pr.folder, "task": pr.task, "url": pr.url,
    })
}

fn repo(repo: &crate::repos::Repo) -> Value {
    let checkout =
        |name: &str, folder: &str, branch: &Option<String>| json!({ "name": name, "folder": folder, "branch": branch });
    let mut row = checkout(&repo.name, &repo.path, &repo.branch);
    row["worktrees"] = repo.worktrees.iter().map(|w| checkout(&w.name, &w.path, &w.branch)).collect();
    row
}

fn agent(row: &AgentRow) -> Value {
    json!({
        "task": row.task, "session": row.session, "runner": row.runner, "model": row.model, "state": row.state,
        "waitsFor": row.waits_for, "station": row.station, "file": row.file, "mood": row.mood,
        "subagents": row.subagents.count, "context": row.context,
    })
}

/// Its number is `card`, as a task's `card` names it.
fn card(card: &Card) -> Value {
    json!({
        "task": card.task, "host": card.host, "run": card.run, "card": card.ticket, "title": card.title, "since": card.since,
        "questions": card.questions,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::activity::Station;
    use crate::model::remote::tests::asking;
    use crate::model::{Action, Origin};
    use crate::repos::{Repo, Worktree};
    use crate::tasks::State;

    /// The lines of `api.ts`'s type `name`.
    fn typed(name: &str) -> &'static str {
        let from = crate::applets::API.split_once(&format!("export type {name} = ")).unwrap().1;
        from.split_once("\n};").unwrap().0
    }

    /// Its fields, those of `Repo` too where it adds to one.
    fn fields(name: &str) -> BTreeSet<String> {
        let of = typed(name);
        let field = |line: &str| {
            Some(line.strip_prefix("  ")?.split_once(':')?.0.to_string())
                .filter(|name| name.chars().all(|c| c.is_ascii_alphabetic()))
        };
        let base = of.starts_with("Repo & {").then(|| ["name", "folder"].map(String::from));
        of.lines().filter_map(field).chain(base.into_iter().flatten()).collect()
    }

    fn keys(row: &Value) -> BTreeSet<String> {
        row.as_object().unwrap().keys().cloned().collect()
    }

    /// The words the type gives field `name`.
    fn words(of: &str, name: &str) -> Vec<String> {
        let line = typed(of).lines().find(|line| line.starts_with(&format!("  {name}:"))).unwrap();
        line.split('"').skip(1).step_by(2).map(String::from).collect()
    }

    fn said<T: serde::Serialize>(words: impl IntoIterator<Item = T>) -> Vec<String> {
        words.into_iter().map(|word| json!(word).as_str().unwrap().to_string()).collect()
    }

    /// `api.ts` says what each list gives: each field, and each word of a closed set.
    #[test]
    fn each_row_is_as_its_type_says() {
        let (mut m, here) = (asking(), Usage::default());
        let worktrees =
            vec![Worktree { name: "fix".into(), path: "/code/fix".into(), branch: Some("fix".into()), locked: true }];
        let app = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees };
        m.update(Action::SetRepos { repos: vec![app] }.sent_by(Origin::System));
        for (ask, name) in
            [(Ask::Tasks, "Task"), (Ask::Repos, "ListedRepo"), (Ask::Agents, "Agent"), (Ask::Cards, "Card")]
        {
            let rows = m.own_list(&ask, 20, &here).unwrap();
            assert_eq!(rows.as_array().unwrap().len(), 1, "{name}: {rows}");
            assert_eq!(fields(name), keys(&rows[0]), "{name}");
        }
        assert_eq!(m.own_list(&Ask::Windows, 20, &here), Err(Refused::Unavailable));

        let repo = m.own_list(&Ask::Repos, 20, &here).unwrap()[0].clone();
        let fix = json!({ "name": "fix", "folder": "/code/fix", "branch": "fix" });
        assert_eq!(repo, json!({ "name": "app", "folder": "/code/app", "branch": null, "worktrees": [fix] }));
        let (task, card) = (
            m.own_list(&Ask::Tasks, 20, &here).unwrap()[0].clone(),
            m.own_list(&Ask::Cards, 20, &here).unwrap()[0].clone(),
        );
        assert_eq!((&task["card"], &card["card"], &card["task"]), (&json!(7), &json!(7), &task["id"]));
        assert_eq!(keys(&card["questions"][0]), fields("Question"));
        assert_eq!(keys(&card["questions"][0]["options"][0]), ["description", "label"].map(String::from).into());
        let of = m.tasks.get_mut(1).unwrap();
        (of.created, of.started_at, of.finished_at) = (Some(1), Some(2), Some(3));
        let task = m.own_list(&Ask::Tasks, 20, &here).unwrap()[0].clone();
        assert_eq!(["filed", "started", "finished"].map(|time| task[time].as_u64()), [Some(1), Some(2), Some(3)]);
        let agent = m.own_list(&Ask::Agents, 20, &here).unwrap()[0].clone();
        assert_eq!((&agent["state"], &agent["waitsFor"]), (&json!("waiting"), &json!("question")));

        use crate::model::remote_agents::Presence::*;
        use crate::sessions::WaitsFor;
        use crate::transcript::Mood;
        let groups = [Group::NeedsYou, Group::Running, Group::Sleeping, Group::Captured, Group::OnHold, Group::Done];
        let group = crate::applets::API.lines().find(|line| line.starts_with("export type TaskGroup =")).unwrap();
        assert_eq!(group.split('"').skip(1).step_by(2).map(String::from).collect::<Vec<_>>(), said(groups));
        let states = [
            State::Captured,
            State::Triaged,
            State::Running,
            State::NeedsYou,
            State::Review,
            State::Stale,
            State::Parked,
            State::Done,
            State::Cleaned,
        ];
        assert_eq!(words("Task", "state"), said(states));
        assert_eq!(words("Agent", "state"), said([Working, Sleeping, Waiting, Ended]));
        let waits = [WaitsFor::Permission, WaitsFor::Question, WaitsFor::Input, WaitsFor::Turn];
        assert_eq!(words("Agent", "waitsFor"), said(waits));
        assert_eq!(words("Agent", "station"), said(Station::DIAL));
        assert_eq!(words("Agent", "mood"), said([Mood::Thinking, Mood::Talking, Mood::Sent]));
    }

    #[test]
    fn machines_routines_and_pull_requests_are_as_their_types_say() {
        use crate::features::Features;
        use crate::model::remote_prs::{CheckState, PrState};
        use crate::prs::{Branch, Login, Named, Pr};
        use crate::routines::{Armed, Level};
        use crate::workers::Access;

        let here = Usage { ram: Some((7, 10)), disk: Some((9, 10)), ..Default::default() };
        let mut m = Model::default();
        let worktrees =
            vec![Worktree { name: "fix".into(), path: "/code/fix".into(), branch: Some("fix".into()), locked: false }];
        let repo =
            |name: &str, worktrees| Repo { name: name.into(), path: format!("/code/{name}"), branch: None, worktrees };
        m.update(Action::SetRepos { repos: vec![repo("app", worktrees), repo("web", vec![])] }.sent_by(Origin::System));

        let macs = m.own_list(&Ask::Machines, 20, &here).unwrap();
        assert_eq!(fields("Machine"), keys(&macs[0]));
        assert_eq!((&macs[0]["here"], &macs[0]["ram"]), (&json!(true), &json!({ "used": 7, "total": 10 })));
        assert_eq!(macs[0]["disk"], json!({ "free": 9, "total": 10 }));
        // Workers are listed with the flag on alone.
        m.workers = crate::model::workers::tests::paired().workers;
        let count = |m: &Model| m.own_list(&Ask::Machines, 20, &here).unwrap().as_array().unwrap().len();
        assert_eq!(count(&m), 2);
        let off = Features::all().with(Feature::Workers, false);
        m.update(Action::SetFeatures { features: off }.sent_by(Origin::System));
        assert_eq!(count(&m), 1);

        let routine = |name: &str, repo: Option<&str>, trigger| Routine {
            name: name.into(),
            file: format!("/r/{name}.md"),
            repo: repo.map(String::from),
            own: false,
            trigger,
            last_due: None,
            next_fire: Some(2_000),
            model: None,
            pick: Default::default(),
            agent: None,
            effort: None,
            permission: None,
            body: "Made up.".into(),
            hash: "h1".into(),
        };
        let listed = vec![
            routine("ci", Some("/code/app"), Trigger::Cron { pattern: "0 * * * *".into() }),
            routine("inbox", None, Trigger::Event { watch: true, every_ms: 60_000 }),
            routine("gone", Some("/code/unlisted"), Trigger::Cron { pattern: "0 * * * *".into() }),
        ];
        // The section's own list is empty: nothing showed it.
        let rows = m.own_list(&Ask::Routines(listed), 20, &here).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 2, "{rows}");
        assert_eq!(fields("Routine"), keys(&rows[0]));
        let ci = (&rows[0]["name"], &rows[0]["repo"], &rows[0]["kind"], &rows[0]["schedule"]);
        assert_eq!(ci, (&json!("ci"), &json!("/code/app"), &json!("cron"), &json!("0 * * * *")));
        assert_eq!((&rows[1]["kind"], &rows[1]["schedule"]), (&json!("watch"), &Value::Null));

        let open = Pr {
            number: 7,
            title: Some("Made up".into()),
            head_ref_name: Some("fix".into()),
            head_repository_owner: Some(Login { login: "o".into() }),
            head_repository: Some(Named { name: "app".into() }),
            ..Pr::default()
        };
        let branches = vec![Branch {
            path: "/code/fix".into(),
            name: "fix".into(),
            slug: Some("o/app".into()),
            ..Branch::default()
        }];
        m.update(Action::SetPrs { repo: "/code/app".into(), prs: vec![open], branches }.sent_by(Origin::System));
        let repos = m.own_list(&Ask::Prs, 20, &here).unwrap();
        assert_eq!(fields("RepoPrs"), keys(&repos[0]));
        assert_eq!(fields("PullRequest"), keys(&repos[0]["prs"][0]));
        assert_eq!((&repos[0]["repo"], &repos[0]["read"]), (&json!("/code/app"), &json!(true)));
        assert_eq!(
            (&repos[0]["prs"][0]["title"], &repos[0]["prs"][0]["folder"]),
            (&json!("Made up"), &json!("/code/fix"))
        );
        assert_eq!(repos[1], json!({ "repo": "/code/web", "read": false, "prs": [] }));

        assert_eq!(words("Machine", "access"), said([Access::Ask, Access::Auto, Access::Full]));
        assert_eq!(words("Routine", "armed"), said([Armed::Off, Armed::On, Armed::Changed]));
        let levels = [Level::Normal, Level::Critical, Level::Immediate, Level::Unassessed];
        assert_eq!(words("Routine", "run"), said(levels));
        assert_eq!(words("PullRequest", "state"), said([PrState::Open, PrState::Merged, PrState::Closed]));
        let checks = [CheckState::Passing, CheckState::Failing, CheckState::Pending, CheckState::None];
        assert_eq!(words("PullRequest", "checks"), said(checks));
    }
}
