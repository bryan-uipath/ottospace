//! The audit: what a task's agent did in the desktop's windows, step by step, for the user to go over
//! afterwards. Taloplex writes it, never the agent. Pure: what a step is and what is let go when; the shell
//! keeps it on disk.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::agent_mode::AppUse;
use crate::model::Model;
use crate::tasks::TaskId;

/// How long a step and its picture are kept.
pub const KEEP_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// The most steps, and pictures, one task keeps: the oldest go first. A read a second for hours would fill the disk.
pub const MOST_STEPS: usize = 5_000;
pub const MOST_PICTURES: usize = 1_000;

/// One read or look, as it ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// ms since 1970.
    pub at: u64,
    pub window: u32,
    /// Its app's name.
    pub app: String,
    pub what: AppUse,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// Its picture's file, named by what it shows: a window that did not change has the one before's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// Why a served step has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_picture: Option<String>,
}

/// `steps`, oldest first, without those let go at `now`. A picture no step left names goes with them.
pub fn kept(steps: Vec<Step>, now: u64) -> Vec<Step> {
    let mut steps: Vec<Step> = steps.into_iter().filter(|s| now.saturating_sub(s.at) < KEEP_MS).collect();
    steps.drain(..steps.len().saturating_sub(MOST_STEPS));
    let mut pictures = BTreeSet::new();
    for step in steps.iter_mut().rev() {
        let Some(picture) = &step.picture else { continue };
        if pictures.contains(picture) || pictures.len() < MOST_PICTURES {
            pictures.insert(picture.clone());
        } else {
            (step.picture, step.no_picture) = (None, Some("let go: the task has too many".into()));
        }
    }
    steps
}

impl Model {
    /// The tasks whose audit goes now: cleared or dismissed, once that notice's Undo is over. Never one only
    /// missing from the list: it may not have been read.
    pub fn audits_over(&self) -> BTreeSet<TaskId> {
        if self.undo_offer.is_some() {
            return BTreeSet::new();
        }
        self.tasks.list.iter().filter(|task| task.dismissed).map(|task| task.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Action, Origin};

    fn step(at: u64, picture: &str) -> Step {
        let picture = Some(picture.to_string());
        Step { at, window: 1, app: "Notes".into(), what: AppUse::Read, refused: None, picture, no_picture: None }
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
    fn the_oldest_go_past_the_most_and_one_picture_of_many_steps_counts_once() {
        let many: Vec<Step> = (0..MOST_PICTURES as u64 + 2).map(|n| step(n, &n.to_string())).collect();
        let left = kept(many, 10);
        assert_eq!(left.iter().filter(|s| s.picture.is_none()).map(|s| s.at).collect::<Vec<_>>(), [0, 1]);
        assert!(left[0].no_picture.is_some());
        let same: Vec<Step> = (0..MOST_STEPS as u64 + 3).map(|n| step(n, "same")).collect();
        let left = kept(same, 10);
        assert_eq!((left.len(), left[0].at), (MOST_STEPS, 3));
        assert!(left.iter().all(|s| s.picture.is_some()));
    }

    #[test]
    fn a_cleared_tasks_audit_goes_once_its_undo_is_over() {
        let mut m = Model::default();
        m.update(Action::OpenCompose { text: "check notes".into() });
        m.update(Action::ComposeEnter);
        let id = m.tasks.list[0].id;
        assert!(m.audits_over().is_empty());
        m.update(Action::RowDismiss { id }.sent_by(Origin::User));
        assert!(m.audits_over().is_empty(), "its agent runs: asked first");
        m.update(Action::QuitConfirm.sent_by(Origin::User));
        let moved = crate::tasks::Moved::Cleared;
        m.undo_offer = Some(crate::model::Notice { moved, until: 9 });
        assert!(m.audits_over().is_empty(), "its Undo is offered: it may come back");
        m.undo_offer = None;
        assert_eq!(m.audits_over(), BTreeSet::from([id]));
    }
}
