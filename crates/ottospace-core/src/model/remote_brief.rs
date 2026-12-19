//! A task's brief for a remote device (`GET tasks/<id>/brief`, the dev transport): its
//! summarized name, its needs line and its brief, as the app holds them. A read only: it never
//! asks the summarizer.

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
    /// Task `task`'s brief at `now` (the shell's clock: the model's stops while the Mac is idle);
    /// `None`: no such task.
    pub fn remote_brief(&self, task: TaskId, now: u64) -> Option<BriefView> {
        let t = self.tasks.get(task)?;
        let shown = t.shown_name(self.features.on(Feature::TaskNames));
        let name = Some(shown.to_string()).filter(|name| *name != t.title);
        let needs = self.needs_line(task).map(str::to_string);
        let read = self.brief_read.iter().find(|(id, _)| *id == task).map(|(_, at)| now.saturating_sub(*at));
        let late = now.saturating_sub(self.now);
        let summary = self.brief_row(task).map(|row| match row {
            Row::Ready(brief) => {
                SummaryView { state: "ready", brief: Some(self.shown(brief, Some(task))), stale: false, age_ms: read }
            }
            Row::Failed => SummaryView { state: "failed", brief: None, stale: false, age_ms: None },
            Row::Pending => match self.brief_stale(task) {
                Some((brief, age)) => {
                    let brief = Some(self.shown(brief, None));
                    SummaryView { state: "pending", brief, stale: true, age_ms: Some(age + late) }
                }
                None => SummaryView { state: "pending", brief: None, stale: false, age_ms: None },
            },
        });
        Some(BriefView { task, title: t.title.clone(), name, needs, summary })
    }

    /// `brief` as the Mac draws it: task `ready`'s links (`brief_links`), none of a stale one
    /// (`None`); no suggestion with `suggested_reply` off.
    fn shown(&self, brief: &Summary, ready: Option<TaskId>) -> Summary {
        let mut brief = brief.clone();
        let links = ready.map(|task| self.brief_links(task)).unwrap_or_default();
        let links = links.into_iter().chain(std::iter::repeat(None));
        for (artifact, link) in brief.artifacts.iter_mut().zip(links) {
            artifact.url = link;
        }
        if self.features.on(Feature::SuggestedReply) { brief } else { brief.unsuggested() }
    }

    /// Topic `brief/<task>`'s value: moves when its name, line or brief does (not as its age grows).
    pub(super) fn remote_brief_topic(&self, task: TaskId) -> Option<u64> {
        let mut view = self.remote_brief(task, self.now)?;
        if let Some(summary) = &mut view.summary {
            summary.age_ms = None;
        }
        Some(super::remote::hash(&view))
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
        {"kind":"ticket","ref":"APP-4","url":"https://made-up.atlassian.net/browse/APP-4"}],
        "choices":["Merge","Wait"],"recommended":0}"##;

    #[test]
    fn a_device_reads_a_tasks_name_line_and_brief_as_the_app_holds_them_never_asking() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        // No reply that needs you: the summarizer has not run, every field null.
        let view = m.remote_brief(id, m.now).expect("a task");
        assert_eq!((view.title.as_str(), &view.name, &view.needs, &view.summary), ("fix login", &None, &None, &None));
        assert_eq!(m.remote_brief(99, m.now), None);
        let quiet = topic(&m, id);
        assert!(quiet.is_some());
        // A reply: the brief is on its way. Reading it asks nothing.
        said(&mut m, id, "Opened #12 (https://github.com/o/r/pull/12). Merge?");
        let pending = m.remote_brief(id, m.now).and_then(|v| v.summary).expect("a row");
        assert_eq!((pending.state, pending.brief.is_none(), pending.stale), ("pending", true, false));
        let item = asked(&m.update(Action::Tick { now: 1_000 }), id).expect("asked at the tick");
        assert_ne!(topic(&m, id), quiet, "the row moved the topic");
        let before = topic(&m, id);
        summarized(&mut m, id, item, ANSWER);
        let view = m.remote_brief(id, m.now).expect("a task");
        assert_eq!(view.needs.as_deref(), Some("Choose: merge or wait"));
        let summary = view.summary.expect("a row");
        assert_eq!((summary.state, summary.stale, summary.age_ms), ("ready", false, Some(0)));
        let brief = summary.brief.expect("read");
        assert_eq!(brief.status, "Made-up fix done");
        // A link on a host not allowed is cut, as the Mac draws it.
        let urls: Vec<Option<&str>> = brief.artifacts.iter().map(|a| a.url.as_deref()).collect();
        assert_eq!(urls, [Some("https://github.com/o/r/pull/12"), None]);
        assert_eq!((brief.choices.len(), brief.recommended), (2, Some(0)));
        assert_ne!(topic(&m, id), before, "the brief moved the topic");
        // Time passing ages it, and moves no topic.
        let read = topic(&m, id);
        m.update(Action::Tick { now: 4_000 });
        assert_eq!(m.remote_brief(id, m.now).and_then(|v| v.summary).and_then(|s| s.age_ms), Some(3_000));
        assert_eq!(topic(&m, id), read);
        // The next reply: the last brief shows, stale, while the next is asked.
        said(&mut m, id, "Pushed. Merge now?");
        m.update(Action::Tick { now: 5_000 });
        let stale = m.remote_brief(id, m.now).and_then(|v| v.summary).expect("a row");
        assert_eq!((stale.state, stale.stale, stale.age_ms), ("pending", true, Some(4_000)));
        // A stale one has no link, as the Mac draws it; the shell's clock, past the model's, ages it.
        assert!(stale.brief.iter().flat_map(|b| &b.artifacts).all(|a| a.url.is_none()));
        let later = m.remote_brief(id, m.now + 500).and_then(|v| v.summary).and_then(|s| s.age_ms);
        assert_eq!(later, Some(4_500));
        // `suggested_reply` off: its suggestion goes, and the topic says so.
        let suggested = topic(&m, id);
        let off = crate::features::Features::all().with(crate::features::Feature::SuggestedReply, false);
        m.update(Action::SetFeatures { features: off });
        let brief = m.remote_brief(id, m.now).and_then(|v| v.summary).and_then(|s| s.brief).expect("the stale one");
        assert_eq!((brief.choices.len(), brief.recommended), (0, None));
        assert_ne!(topic(&m, id), suggested);
        m.update(Action::SetFeatures { features: crate::features::Features::all() });
        assert_eq!(m.remote_brief(id, m.now).and_then(|v| v.needs), None, "the line was the last reply's");
        let json = serde_json::to_value(m.remote_brief(id, m.now)).unwrap_or_default();
        assert_eq!(json["summary"]["brief"]["next"], "Merge", "{json}");
    }

    #[test]
    fn a_name_shows_with_task_names_on_and_a_failed_brief_says_none_will_come() {
        let mut m = crate::model::chat::tests::two_live();
        let id = m.tasks.list[0].id;
        m.tasks.list[0].name = Some("Login".into());
        assert_eq!(m.remote_brief(id, m.now).and_then(|v| v.name).as_deref(), Some("Login"));
        let off = crate::features::Features::all().with(crate::features::Feature::TaskNames, false);
        m.update(Action::SetFeatures { features: off });
        assert_eq!(m.remote_brief(id, m.now).and_then(|v| v.name), None);
        said(&mut m, id, "Merge?");
        let item = asked(&m.update(Action::Tick { now: 1_000 }), id).expect("asked");
        m.update(Action::TaskSummarized { id, item, answer: Err("no model".into()) }.sent_by(Origin::System));
        let failed = m.remote_brief(id, m.now).and_then(|v| v.summary).expect("a row");
        assert_eq!((failed.state, failed.brief), ("failed", None));
        // `task_summaries` off: no row.
        let off = crate::features::Features::all().with(crate::features::Feature::TaskSummaries, false);
        m.update(Action::SetFeatures { features: off });
        assert_eq!(m.remote_brief(id, m.now).and_then(|v| v.summary), None);
    }
}
