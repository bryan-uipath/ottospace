//! Short task names and needs lines (`task_names` flag): `Effect::NameTask` and
//! `Effect::SummarizeNeeds` ask the summarizer, `claude -p` with no tools
//! (`ottospace_agents::summarize`), one at a time; its answer goes back as `TaskNamed` or `TaskNeeds`.
//! In a test run, the stand-in `OTTOSPACE_SUMMARIZE` names, or none.

use std::process::Command;

use gpui::{Context, Window};
use ottospace_core::features::Feature;
use ottospace_core::{Action, Effect, Origin};

use crate::dictate_card::{answer, no_tools_answer};
use crate::{Workspace, config};

/// `input` to the summarizer told `system` (`summarize::claude` or `needs`): its raw answer.
/// Waits: off the main thread.
fn summarize(input: &str, system: fn(&str) -> Option<ottospace_agents::Argv>) -> Result<String, String> {
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let stand_in = std::env::var("OTTOSPACE_SUMMARIZE").map_err(|_| "no summarizer in a test run")?;
        return answer(Command::new(stand_in), input);
    }
    let settings = config::live().summarize.clone().unwrap_or_default();
    let argv = system(settings.model()).ok_or("summarize.model is no model")?;
    no_tools_answer(argv, input, "ottospace-summarize")
}

impl Workspace {
    /// `Effect::NameTask` or `Effect::SummarizeNeeds`: queued; one call runs at a time, so a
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
        // The flag turned off: nothing more goes out (the core asks again once it is on).
        if !self.on(Feature::TaskNames) {
            self.naming.clear();
        }
        if self.naming.is_empty() {
            self.naming_busy = false;
            return;
        }
        let (input, system, done): (String, fn(&str) -> _, Box<dyn FnOnce(Result<String, String>) -> Action>) =
            match self.naming.remove(0) {
                Effect::NameTask { id, title } => (
                    ottospace_agents::summarize::input(&title),
                    ottospace_agents::summarize::claude,
                    Box::new(move |answer| Action::TaskNamed { id, answer }),
                ),
                Effect::SummarizeNeeds { id, item, reply } => (
                    ottospace_agents::summarize::reply_input(&reply),
                    ottospace_agents::summarize::needs,
                    Box::new(move |answer| Action::TaskNeeds { id, item, answer }),
                ),
                _ => return self.name_next(window, cx),
            };
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_executor().spawn(async move { summarize(&input, system) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(done(answer), Origin::System, window, cx);
                this.name_next(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
