//! A device's `POST say`, routed on the Mac: the core writes the router's input
//! (`Model::remote_say_input`), the router (`claude -p` with no tools, the summarizer's model,
//! `ottospace_agents::say`) answers off the main thread, and the core checks its decision
//! (`remote_say_check`). The transport then carries it out as the device's own request. In a test
//! run, the stand-in `OTTOSPACE_SAY` names answers, or none. Neither words nor answer are logged.

use std::process::Command;
use std::sync::Mutex;

use gpui::{Context, Window};
use ottospace_core::model::remote_say::{self, Decision};
use ottospace_core::{Action, Origin};
use ottospace_remote::server::{Ask, Call, Reply};
use serde_json::json;

use crate::dictate_card::{answer, no_tools_answer};
use crate::{Workspace, config};

/// One router at a time, as one clip is heard at a time.
static ONE: Mutex<()> = Mutex::new(());

/// The router's raw answer to `input`. Waits: off the main thread.
fn route(input: &str) -> Result<String, String> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let stand_in = std::env::var("OTTOSPACE_SAY").map_err(|_| "no router in a test run")?;
        return answer(Command::new(stand_in), input);
    }
    let settings = config::live().summarize.clone().unwrap_or_default();
    let argv = ottospace_agents::say::claude(settings.model()).ok_or("summarize.model is no model")?;
    no_tools_answer(argv, input, "ottospace-say")
}

impl Workspace {
    /// `Ask::Say`: the router asked off the main thread; its checked decision is the reply.
    pub(super) fn remote_say(&mut self, call: Call, window: &Window, cx: &mut Context<Self>) {
        let Ask::Say { text, context, propose } = call.ask else { return };
        let context =
            remote_say::Context { task: context.task, pane: context.pane, repo: context.repo, note: context.note };
        // A repository cloned since the last scan is a candidate, as `remote_file` reads them.
        self.model.update(Action::SetRepos { repos: crate::repos::scan() }.sent_by(Origin::System));
        let input = self.model.remote_say_input(&text, &context);
        let reply = call.reply;
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx.background_executor().spawn(async move { route(&input) }).await;
            let _ = this.update_in(cx, |this, _, _| drop(reply.send(this.remote_routed(answer, propose))));
        })
        .detach();
    }

    /// The router's answer checked against the model as it is now: `{"decision", "line"}`, or 403
    /// with the decision when the device may not carry it out, or 503 when the router failed.
    fn remote_routed(&self, answer: Result<String, String>, propose: bool) -> Reply {
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => return Reply::Json(503, json!({ "error": format!("the router: {why}") })),
        };
        let decision = self.model.remote_say_check(Decision::parse(&answer));
        if !propose && !decision.allowed(self.remote.grants()) {
            return Reply::Json(403, json!({ "error": "this device may not do that", "decision": decision }));
        }
        Reply::Json(200, json!({ "decision": decision, "line": decision.line() }))
    }
}
