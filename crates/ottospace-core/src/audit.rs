//! The audit: what a task's agent did in the desktop's windows, step by step, for the user to go over
//! afterwards. Taloplex writes it, never the agent. Pure: what a step is and what is let go when; the shell
//! keeps it on disk.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::ax::Frame;
use crate::model::Model;
use crate::tasks::TaskId;

/// How long a step and its picture are kept.
pub const KEEP_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// The most steps, and pictures, one task keeps, as each sweep leaves it. A read a second for hours would fill the disk.
pub const MOST_STEPS: usize = 5_000;
pub const MOST_PICTURES: usize = 1_000;

/// One read, look, press or field filled, as it ended.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// ms since 1970; no two of a run share one. A later line with the same time is the same step, as it ended.
    pub at: u64,
    pub window: u32,
    /// Its app's name.
    pub app: String,
    /// An `AppUse`, as its file says it (`read`): one a newer build wrote is kept.
    pub what: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// What an act was on, and the text it put there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<Control>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typed: Option<String>,
    /// An act's window right before it, as `picture`; then `picture` is it right after.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// Why an act has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_before: Option<String>,
    /// Its picture's file, named by what it shows: a window that did not change has the one before's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// Why a served step has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_picture: Option<String>,
}

/// The control an act was on: outlined on its pictures by who shows them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub role: String,
    /// What the app called it in the read the act was asked from, on one line.
    pub name: String,
    /// Where it was in its window, in points, and the window's size.
    pub at: Frame,
    pub of: [f64; 2],
}

/// `lines`, as written, without those let go at `now`: each step once, oldest first. Past the most, refusals go
/// first (not an act that was tried): an agent refused again and again pushes out nothing it did. A picture no step left names goes too.
pub fn kept(lines: Vec<Step>, now: u64) -> Vec<Step> {
    let mut steps: BTreeMap<u64, Step> = BTreeMap::new();
    for step in lines.into_iter().filter(|s| now.saturating_sub(s.at) < KEEP_MS) {
        // The two lines of a read may come in either order; an act's come in its own.
        if step.picture.is_some() || steps.get(&step.at).is_none_or(|had| had.picture.is_none()) {
            steps.insert(step.at, step);
        }
    }
    let mut over = steps.len().saturating_sub(MOST_STEPS);
    for refusals in [true, false] {
        steps.retain(|_, step| {
            let goes = over > 0 && (!refusals || step.refused.is_some() && step.control.is_none());
            over -= usize::from(goes);
            !goes
        });
    }
    let mut steps: Vec<Step> = steps.into_values().collect();
    let mut pictures = BTreeSet::new();
    for step in steps.iter_mut().rev() {
        for (picture, none) in [(&mut step.picture, &mut step.no_picture), (&mut step.before, &mut step.no_before)] {
            let Some(name) = picture.as_ref() else { continue };
            if pictures.contains(name) || pictures.len() < MOST_PICTURES {
                pictures.insert(name.clone());
            } else {
                (*picture, *none) = (None, Some("let go: the task has too many".into()));
            }
        }
    }
    steps
}

impl Model {
    /// Task `id`'s audit's name: its number and when its agent first started, so another task given the same
    /// number (another tasks folder) has its own.
    pub fn audit_name(&self, id: TaskId) -> String {
        format!("{id}-{}", self.tasks.get(id).and_then(|task| task.started_at).unwrap_or(0))
    }

    /// The audits whose task the user cleared or dismissed (a done one clears by itself too), a call's members'
    /// with it. Not one a client dismissed: an agent could have its own record deleted.
    pub fn audits_over(&self) -> BTreeSet<String> {
        let over = |id| self.tasks.get(id).is_some_and(|task| task.dismissed && !task.client_dismissed);
        self.tasks.all().filter(|t| over(t.id) || over(self.tasks.host(t.id))).map(|t| self.audit_name(t.id)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};

    fn step(at: u64, picture: &str) -> Step {
        let picture = Some(picture.to_string());
        Step { at, window: 1, app: "Notes".into(), what: "read".into(), picture, ..Step::default() }
    }

    fn refused(at: u64) -> Step {
        Step { picture: None, refused: Some("covered".into()), ..step(at, "") }
    }

    #[test]
    fn a_step_goes_after_seven_days() {
        let steps = vec![step(0, "a"), step(1, "b")];
        assert_eq!(kept(steps.clone(), KEEP_MS - 1), steps);
        assert_eq!(kept(steps.clone(), KEEP_MS), steps[1..]);
        // A clock set back lets none go.
        assert_eq!(kept(steps.clone(), 0), steps);
    }

    #[test]
    fn a_step_and_its_picture_are_one_whichever_line_came_first() {
        let bare = Step { picture: None, ..step(5, "") };
        assert_eq!(kept(vec![bare.clone(), step(5, "a"), step(3, "b")], 9), [step(3, "b"), step(5, "a")]);
        assert_eq!(kept(vec![step(5, "a"), bare], 9), [step(5, "a")]);
    }

    /// An act is written before it is done; its line after it is the one kept, pictured or not.
    #[test]
    fn an_act_keeps_its_picture_before_and_what_came_of_it() {
        let act = Step { before: Some("a".into()), ..step(5, "b") };
        let begun = Step { picture: None, no_picture: Some("not yet".into()), ..act.clone() };
        assert_eq!(kept(vec![begun.clone(), act.clone()], 9), [act]);
        let gone = Step { no_picture: Some("the window is gone".into()), ..begun.clone() };
        assert_eq!(kept(vec![begun, gone.clone()], 9), [gone]);
        // Two pictures a step: both count, the after kept first.
        let many = (0..MOST_PICTURES as u64).map(|n| Step { before: Some(format!("{n}-")), ..step(n, &n.to_string()) });
        let left = kept(many.collect(), 10);
        let pictures = left.iter().flat_map(|s| [&s.before, &s.picture]).flatten().count();
        assert_eq!((pictures, left[0].no_before.is_some()), (MOST_PICTURES, true));
    }

    #[test]
    fn past_the_most_refusals_go_first_then_the_oldest() {
        let flood: Vec<Step> = [step(0, "a")].into_iter().chain((1..=MOST_STEPS as u64 + 3).map(refused)).collect();
        let left = kept(flood, 10);
        assert_eq!((left.len(), &left[0], left[1].at), (MOST_STEPS, &step(0, "a"), 5));
        // An act that failed may have been done: no refusal.
        let control = Control { role: "AXButton".into(), name: "Send".into(), at: Frame::default(), of: [1., 1.] };
        let tried = Step { control: Some(control), ..refused(0) };
        let flood = [tried.clone()].into_iter().chain((1..=MOST_STEPS as u64 + 3).map(refused));
        assert_eq!(kept(flood.collect(), 10)[0], tried);
        let same: Vec<Step> = (0..MOST_STEPS as u64 + 3).map(|n| step(n, "same")).collect();
        let left = kept(same, 10);
        assert_eq!((left.len(), left[0].at), (MOST_STEPS, 3));
        assert!(left.iter().all(|s| s.picture.is_some()), "one picture of many steps counts once");
        let many: Vec<Step> = (0..MOST_PICTURES as u64 + 2).map(|n| step(n, &n.to_string())).collect();
        let left = kept(many, 10);
        assert_eq!(left.iter().filter(|s| s.picture.is_none()).map(|s| s.at).collect::<Vec<_>>(), [0, 1]);
        assert!(left[0].no_picture.is_some());
    }

    #[test]
    fn an_audit_is_over_once_the_user_clears_its_task_never_by_a_client() {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "check notes".into() });
        m.update(Action::ComposeEnter);
        let id = m.tasks.list[0].id;
        m.tasks.list[0].started_at = Some(70);
        assert_eq!(m.audit_name(id), format!("{id}-70"));
        m.update(Action::RowDismiss { id }.sent_by(Origin::User));
        assert!(m.audits_over().is_empty(), "its agent runs: asked first");
        m.update(Action::QuitConfirm.sent_by(Origin::User));
        assert_eq!(m.audits_over(), BTreeSet::from([format!("{id}-70")]));
        m.update(Action::TaskUndo.sent_by(Origin::User));
        assert!(m.audits_over().is_empty(), "back");
        // A client's dismissal of one no agent runs.
        let other = m.tasks.add("other".into(), 3, crate::tasks::State::Done);
        m.update(Action::TaskDismiss { id: other }.sent_by(Origin::Socket));
        assert!(m.tasks.get(other).is_some_and(|t| t.dismissed) && m.audits_over().is_empty());
    }
}
