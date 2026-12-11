//! A task's brief for a remote device (`GET tasks/<id>/brief`, the dev transport): its
//! summarized name, its needs line and its brief, as the app holds them. A read only: it never
//! asks the summarizer.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde::Serialize;

use super::Model;
use crate::features::Feature;
use crate::summary::{Row, Summary};
use crate::tasks::TaskId;

/// What the summarizer said of a task. Null where it has not run (or its flag is off).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BriefView {
    pub task: TaskId,
    pub title: String,
    /// A few words for a long title (`task_names`).
    pub name: Option<String>,
    /// What its agent's last reply needs from the user, in one line, while it needs you.
    pub needs: Option<String>,
    /// Its brief's row (`task_summaries`), while it needs you for a reply.
    pub summary: Option<SummaryView>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SummaryView {
    /// `pending` (asked, or about to be), `ready`, `failed` (none will come).
    pub state: &'static str,
    /// The brief, its links only those on allowed hosts; while pending, the previous reply's.
    pub brief: Option<Summary>,
    /// `brief` is the previous reply's, the next on its way.
    pub stale: bool,
    /// How long ago `brief` was read, ms.
    pub age_ms: Option<u64>,
}

impl Model {
    /// Task `task`'s brief; `None`: no such task.
    pub fn remote_brief(&self, task: TaskId) -> Option<BriefView> {
        let t = self.tasks.get(task)?;
        let name = t.name.clone().filter(|_| self.features.on(Feature::TaskNames));
        let needs = self.needs_line(task).map(str::to_string);
        let read = self.brief_read.iter().find(|(id, _)| *id == task).map(|(_, at)| self.now.saturating_sub(*at));
        let summary = self.brief_row(task).map(|row| match row {
            Row::Ready(brief) => {
                SummaryView { state: "ready", brief: Some(self.linked(brief)), stale: false, age_ms: read }
            }
            Row::Failed => SummaryView { state: "failed", brief: None, stale: false, age_ms: None },
            Row::Pending => match self.brief_stale(task) {
                Some((brief, age)) => {
                    SummaryView { state: "pending", brief: Some(self.linked(brief)), stale: true, age_ms: Some(age) }
                }
                None => SummaryView { state: "pending", brief: None, stale: false, age_ms: None },
            },
        });
        Some(BriefView { task, title: t.title.clone(), name, needs, summary })
    }

    /// `brief` with each link kept only while its host is allowed, as the Mac draws it.
    fn linked(&self, brief: &Summary) -> Summary {
        let mut brief = brief.clone();
        for artifact in &mut brief.artifacts {
            artifact.url = artifact.url.take().filter(|url| crate::summary::on_hosts(url, &self.brief_hosts));
        }
        brief
    }

    /// Topic `brief/<task>` for each task in the inbox: moves when its name, line or brief does
    /// (not as its age grows).
    pub(super) fn remote_brief_topics(&self) -> Vec<(String, u64)> {
        let topic = |(_, task): (_, &crate::tasks::Task)| {
            let mut view = self.remote_brief(task.id)?;
            if let Some(summary) = &mut view.summary {
                summary.age_ms = None;
            }
            let mut hasher = DefaultHasher::new();
            serde_json::to_string(&view).unwrap_or_default().hash(&mut hasher);
            Some((format!("brief/{}", task.id), hasher.finish()))
        };
        self.task_inbox().into_iter().filter_map(topic).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::model::{Action, Origin};
    use crate::transcript::{Event, Outcome, Text};

    fn said(m: &mut crate::model::Model, id: u32, words: &str) {
        let events = vec![
            Event::TurnStarted,
            Event::Text { text: Text::new(words) },
            Event::TurnFinished { outcome: Outcome::Completed },
        ];
        m.update(Action::AgentEvents { task: crate::talk::Subject::Task(id), events, at: 5 }.sent_by(Origin::System));
    }

    /// The reply each tick asks a brief for, of task `id`.
    fn asked(effects: &[crate::model::Effect], id: u32) -> Option<u64> {
        effects.iter().find_map(|e| match e {
            crate::model::Effect::SummarizeTask { id: task, item, .. } if *task == id => Some(*item),
            _ => None,
        })
    }

    fn summarized(m: &mut crate::model::Model, id: u32, item: u64, answer: &str) {
        m.update(Action::TaskSummarized { id, item, answer: Ok(answer.into()) }.sent_by(Origin::System));
    }

    fn topic(m: &crate::model::Model, id: u32) -> Option<u64> {
        let name = format!("brief/{id}");
        m.remote_digest().into_iter().find(|(topic, _)| *topic == name).map(|(_, value)| value)
    }

    const ANSWER: &str = r##"{"status":"Made-up fix done","next":"Merge","needs_you":"Choose: merge or wait",
        "artifacts":[{"kind":"pr","ref":"#12","url":"https://github.com/o/r/pull/12"},
        {"kind":"ticket","ref":"APP-4","url":"https://made-up.atlassian.net/browse/APP-4"}]}"##;

    #[test]
    fn a_device_reads_a_tasks_name_line_and_brief_as_the_app_holds_them_never_asking() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        // No reply that needs you: the summarizer has not run, every field null.
        let view = m.remote_brief(id).expect("a task");
        assert_eq!((view.title.as_str(), &view.name, &view.needs, &view.summary), ("fix login", &None, &None, &None));
        assert_eq!(m.remote_brief(99), None);
        let quiet = topic(&m, id);
        assert!(quiet.is_some());
        // A reply: the brief is on its way. Reading it asks nothing.
        said(&mut m, id, "Opened #12 (https://github.com/o/r/pull/12). Merge?");
        let pending = m.remote_brief(id).and_then(|v| v.summary).expect("a row");
        assert_eq!((pending.state, pending.brief.is_none(), pending.stale), ("pending", true, false));
        let item = asked(&m.update(Action::Tick { now: 1_000 }), id).expect("asked at the tick");
        assert_ne!(topic(&m, id), quiet, "the row moved the topic");
        let before = topic(&m, id);
        summarized(&mut m, id, item, ANSWER);
        let view = m.remote_brief(id).expect("a task");
        assert_eq!(view.needs.as_deref(), Some("Choose: merge or wait"));
        let summary = view.summary.expect("a row");
        assert_eq!((summary.state, summary.stale, summary.age_ms), ("ready", false, Some(0)));
        let brief = summary.brief.expect("read");
        assert_eq!(brief.status, "Made-up fix done");
        // A link on a host not allowed is cut, as the Mac draws it.
        let urls: Vec<Option<&str>> = brief.artifacts.iter().map(|a| a.url.as_deref()).collect();
        assert_eq!(urls, [Some("https://github.com/o/r/pull/12"), None]);
        assert_ne!(topic(&m, id), before, "the brief moved the topic");
        // Time passing ages it, and moves no topic.
        let read = topic(&m, id);
        m.update(Action::Tick { now: 4_000 });
        assert_eq!(m.remote_brief(id).and_then(|v| v.summary).and_then(|s| s.age_ms), Some(3_000));
        assert_eq!(topic(&m, id), read);
        // The next reply: the last brief shows, stale, while the next is asked.
        said(&mut m, id, "Pushed. Merge now?");
        m.update(Action::Tick { now: 5_000 });
        let stale = m.remote_brief(id).and_then(|v| v.summary).expect("a row");
        assert_eq!((stale.state, stale.stale, stale.age_ms), ("pending", true, Some(4_000)));
        assert_eq!(m.remote_brief(id).and_then(|v| v.needs), None, "the line was the last reply's");
        let json = serde_json::to_value(m.remote_brief(id)).unwrap_or_default();
        assert_eq!(json["summary"]["brief"]["next"], "Merge", "{json}");
    }

    #[test]
    fn a_name_shows_with_task_names_on_and_a_failed_brief_says_none_will_come() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        m.tasks.list[0].name = Some("Login".into());
        assert_eq!(m.remote_brief(id).and_then(|v| v.name).as_deref(), Some("Login"));
        let off = crate::features::Features::all().with(crate::features::Feature::TaskNames, false);
        m.update(Action::SetFeatures { features: off });
        assert_eq!(m.remote_brief(id).and_then(|v| v.name), None);
        said(&mut m, id, "Merge?");
        let item = asked(&m.update(Action::Tick { now: 1_000 }), id).expect("asked");
        m.update(Action::TaskSummarized { id, item, answer: Err("no model".into()) }.sent_by(Origin::System));
        let failed = m.remote_brief(id).and_then(|v| v.summary).expect("a row");
        assert_eq!((failed.state, failed.brief), ("failed", None));
        // `task_summaries` off: no row.
        let off = crate::features::Features::all().with(crate::features::Feature::TaskSummaries, false);
        m.update(Action::SetFeatures { features: off });
        assert_eq!(m.remote_brief(id).and_then(|v| v.summary), None);
    }
}
