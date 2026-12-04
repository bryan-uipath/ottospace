//! Short task names (`task_names` flag): `Effect::NameTask` asks the summarizer, `claude -p` with
//! no tools (`ottospace_agents::summarize`), one at a time; its answer goes back as `TaskNamed`.
//! In a test run, the stand-in `OTTOSPACE_SUMMARIZE` names, or none.

use std::process::Command;

use gpui::{Context, Window};
use ottospace_core::features::Feature;
use ottospace_core::tasks::TaskId;
use ottospace_core::{Action, Origin};

use crate::dictate_card::{answer, no_tools_answer};
use crate::{Workspace, config};

/// `title` to the summarizer: its raw answer. Waits: off the main thread.
fn summarize(title: &str) -> Result<String, String> {
    let input = ottospace_agents::summarize::input(title);
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let stand_in = std::env::var("OTTOSPACE_SUMMARIZE").map_err(|_| "no summarizer in a test run")?;
        return answer(Command::new(stand_in), &input);
    }
    let settings = config::live().summarize.clone().unwrap_or_default();
    let argv = ottospace_agents::summarize::claude(settings.model()).ok_or("summarize.model is no model")?;
    no_tools_answer(argv, &input, "ottospace-summarize")
}

impl Workspace {
    /// `Effect::NameTask`: queued; one call runs at a time, so a first run with many long titles
    /// starts no crowd of CLIs.
    pub(crate) fn name_task(&mut self, id: TaskId, title: String, window: &Window, cx: &mut Context<Self>) {
        self.naming.push((id, title));
        if !self.naming_busy {
            self.naming_busy = true;
            self.name_next(window, cx);
        }
    }

    /// The next queued title to the summarizer, its answer to the core, then the one after.
    fn name_next(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The flag turned off: no title more goes out (the core asks again once it is on).
        if !self.on(Feature::TaskNames) {
            self.naming.clear();
        }
        if self.naming.is_empty() {
            self.naming_busy = false;
            return;
        }
        let (id, title) = self.naming.remove(0);
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_executor().spawn(async move { summarize(&title) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.dispatch(Action::TaskNamed { id, answer }, Origin::System, window, cx);
                this.name_next(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
