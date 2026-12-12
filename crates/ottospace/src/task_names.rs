//! Short task names and needs lines (`task_names` flag), and task briefs (`task_summaries`):
//! `Effect::NameTask`, `SummarizeNeeds` and `SummarizeTask` ask the summarizer, `claude -p` with no
//! tools (`ottospace_agents::summarize`), one at a time; its answer goes back as `TaskNamed`,
//! `TaskNeeds` or `TaskSummarized`. In a test run, the stand-ins `OTTOSPACE_SUMMARIZE` (names, needs)
//! and `OTTOSPACE_TASK_SUMMARY` (briefs) answer, or none.

use std::process::Command;

use gpui::{Context, Window};
use ottospace_core::features::Feature;
use ottospace_core::{Action, Effect, Origin};

use crate::Workspace;
use crate::dictate_card::{answer, no_tools_answer};
use ottospace_core::agents::OneShot;

/// `input` to the secretary `by` told `system` (`summarize::claude`, `needs` or `brief`): its raw
/// answer. In a test run, the program `stand_in` names. Waits: off the main thread.
fn summarize(
    input: &str,
    system: fn(&str) -> Option<ottospace_agents::Argv>,
    stand_in: &str,
    by: Result<OneShot, String>,
) -> Result<String, String> {
    let by = by?;
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let stand_in = std::env::var(stand_in).map_err(|_| "no summarizer in a test run")?;
        return answer(stand_in_for(stand_in, &by), input);
    }
    let argv = system(&by.model).ok_or("the secretary's model is no model")?;
    no_tools_answer(argv, input, "ottospace-summarize")
}

/// A test run's stand-in for the secretary, told its model (`OTTOSPACE_SECRETARY_MODEL`).
pub(crate) fn stand_in_for(program: String, by: &OneShot) -> Command {
    let mut command = Command::new(program);
    command.env("OTTOSPACE_SECRETARY_MODEL", &by.model);
    command
}

impl Workspace {
    /// `Effect::NameTask`, `SummarizeNeeds` or `SummarizeTask`: queued; one call runs at a time, so a
    /// first run with many long titles starts no crowd of CLIs.
    pub(crate) fn summarize_effect(&mut self, effect: &Effect, window: &Window, cx: &mut Context<Self>) {
        self.naming.push(effect.clone());
        if !self.naming_busy {
            self.naming_busy = true;
            self.name_next(window, cx);
        }
    }

    /// The next queued job to the summarizer, its answer to the core, then the one after.
    fn name_next(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Its flag turned off: nothing more goes out (the core asks again once it is on).
        let (names, briefs) = (self.on(Feature::TaskNames), self.on(Feature::TaskSummaries));
        self.naming.retain(|job| if matches!(job, Effect::SummarizeTask { .. }) { briefs } else { names });
        if self.naming.is_empty() {
            self.naming_busy = false;
            return;
        }
        type Done = Box<dyn FnOnce(Result<String, String>) -> Action>;
        let summarize_env = "OTTOSPACE_SUMMARIZE";
        type Job = (String, fn(&str) -> Option<ottospace_agents::Argv>, &'static str, Done);
        let (job, by): (Job, _) = match self.naming.remove(0) {
            Effect::NameTask { id, title, by } => (
                (
                    ottospace_agents::summarize::input(&title),
                    ottospace_agents::summarize::claude,
                    summarize_env,
                    Box::new(move |answer| Action::TaskNamed { id, answer }),
                ),
                by,
            ),
            Effect::SummarizeNeeds { id, item, reply, by } => (
                (
                    ottospace_agents::summarize::reply_input(&reply),
                    ottospace_agents::summarize::needs,
                    summarize_env,
                    Box::new(move |answer| Action::TaskNeeds { id, item, answer }),
                ),
                by,
            ),
            // The flag as it is now: turned off while queued, not asked.
            Effect::SummarizeTask { id, item, input, suggest, by } => (
                (
                    input,
                    if suggest && self.on(Feature::SuggestedReply) {
                        ottospace_agents::summarize::brief_suggesting
                    } else {
                        ottospace_agents::summarize::brief
                    },
                    "OTTOSPACE_TASK_SUMMARY",
                    Box::new(move |answer| Action::TaskSummarized { id, item, answer }),
                ),
                by,
            ),
            _ => return self.name_next(window, cx),
        };
        let (input, system, stand_in, done) = job;
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_executor().spawn(async move { summarize(&input, system, stand_in, by) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(done(answer), Origin::System, window, cx);
                this.name_next(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
