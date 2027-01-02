//! What `config.ts` lists of the model (`tasks.list`, `repos.list`, ...), in `api.ts`'s words. The shell hides the live passes
//! in it and sends it.

use serde_json::{Value, json};

use super::Model;
use super::config_ts::Ask;
use super::remote::Card;
use super::remote_agents::AgentRow;

impl Model {
    /// The answer to `ask`, as it is now; none: the model has none.
    pub fn own_list(&self, ask: &Ask) -> Option<Value> {
        match ask {
            Ask::Tasks => Some(json!(self.remote_tasks())),
            Ask::Repos => Some(self.repos.iter().map(repo).collect()),
            Ask::Agents => Some(self.remote_agents().iter().map(agent).collect()),
            Ask::Cards => Some(self.remote_cards().iter().map(card).collect()),
            _ => None,
        }
    }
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
    use crate::tasks::{Group, State};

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
        let mut m = asking();
        let worktrees =
            vec![Worktree { name: "fix".into(), path: "/code/fix".into(), branch: Some("fix".into()), locked: true }];
        let app = Repo { name: "app".into(), path: "/code/app".into(), branch: None, worktrees };
        m.update(Action::SetRepos { repos: vec![app] }.sent_by(Origin::System));
        for (ask, name) in
            [(Ask::Tasks, "Task"), (Ask::Repos, "ListedRepo"), (Ask::Agents, "Agent"), (Ask::Cards, "Card")]
        {
            let rows = m.own_list(&ask).unwrap();
            assert_eq!(rows.as_array().unwrap().len(), 1, "{name}: {rows}");
            assert_eq!(fields(name), keys(&rows[0]), "{name}");
        }
        assert_eq!(m.own_list(&Ask::Windows), None);

        let repo = m.own_list(&Ask::Repos).unwrap()[0].clone();
        let fix = json!({ "name": "fix", "folder": "/code/fix", "branch": "fix" });
        assert_eq!(repo, json!({ "name": "app", "folder": "/code/app", "branch": null, "worktrees": [fix] }));
        let (task, card) = (m.own_list(&Ask::Tasks).unwrap()[0].clone(), m.own_list(&Ask::Cards).unwrap()[0].clone());
        assert_eq!((&task["card"], &card["card"], &card["task"]), (&json!(7), &json!(7), &task["id"]));
        assert_eq!(keys(&card["questions"][0]), fields("Question"));
        assert_eq!(keys(&card["questions"][0]["options"][0]), ["description", "label"].map(String::from).into());
        let agent = m.own_list(&Ask::Agents).unwrap()[0].clone();
        assert_eq!((&agent["state"], &agent["waitsFor"]), (&json!("waiting"), &json!("question")));

        use crate::model::remote_agents::Presence::*;
        use crate::sessions::WaitsFor;
        use crate::transcript::Mood;
        let groups = [Group::NeedsYou, Group::Running, Group::Sleeping, Group::Captured, Group::OnHold, Group::Done];
        assert_eq!(words("Task", "group"), said(groups));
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
}
