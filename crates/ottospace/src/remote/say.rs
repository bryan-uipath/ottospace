//! A device's `POST say`, routed on the Mac: the core writes the router's input
//! (`Model::remote_say_input`), the router (the dispatcher's `claude -p`: under the user's rules for
//! a device as strong as the user, else with no tools; `ottospace_agents::say`) answers off the main thread, and the core checks its decision
//! (`remote_say_decide`). The transport then carries it out as the device's own request. In a test
//! run, the stand-in `OTTOSPACE_SAY` names answers, or none. Neither words nor answer are logged.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Instant;

use gpui::{Context, Window};
use ottospace_core::model::remote_say;
use ottospace_core::{Action, Origin};
use ottospace_remote::server::{Ask, Call, ROUTE_TIMEOUT, Reply};
use serde_json::json;

use crate::Workspace;
use crate::dictate_card::{Job, answer, dispatcher_answer, one_shot_answer, stand_in_answer};
use ottospace_core::agents::OneShot;

/// A router runs: another `say` is refused at once, never queued.
static ROUTING: AtomicBool = AtomicBool::new(false);

/// Lets the next `say` route once this one's router is done, however it ends.
struct Routing;

impl Drop for Routing {
    fn drop(&mut self) {
        ROUTING.store(false, SeqCst);
    }
}

/// The router's raw answer to `input`, from the dispatcher `by` in `mode` (`--permission-mode`).
/// Waits: off the main thread.
/// `tools`: the user's rules apply (`as_a_task`), else none (`no_tools`).
/// With tools, its job too when one ran (`dispatcher_answer`).
fn route(
    input: &str,
    by: Result<OneShot, String>,
    mode: Option<&str>,
    tools: bool,
) -> Result<(String, Option<Job>), String> {
    let by = by?;
    if std::env::var_os("OTTOSPACE_E2E").is_some() {
        let stand_in = std::env::var("OTTOSPACE_SAY").map_err(|_| "no router in a test run")?;
        let command = crate::task_names::stand_in_for(stand_in, &by);
        return if tools { stand_in_answer(command, input) } else { answer(command, input).map(|out| (out, None)) };
    }
    let system = ottospace_agents::say::SYSTEM;
    match tools {
        true => {
            let argv = ottospace_agents::translate::as_a_task(&by.model, system, mode);
            dispatcher_answer(argv.ok_or("the dispatcher's model is no model")?, input, "ottospace-say")
        }
        false => {
            let argv = ottospace_agents::translate::no_tools(&by.model, system);
            one_shot_answer(argv.ok_or("the dispatcher's model is no model")?, input, "ottospace-say")
                .map(|out| (out, None))
        }
    }
}

/// `reply` with the words beside it, so the device keeps them: added before the gate, never after.
fn with_words(mut reply: Reply, words: &str) -> Reply {
    if let Reply::Json(_, body) = &mut reply {
        body["text"] = words.into();
    }
    reply
}

impl Workspace {
    /// `Ask::Say`: the router asked off the main thread; its checked decision is the reply.
    pub(super) fn remote_say(&mut self, call: Call, window: &Window, cx: &mut Context<Self>) {
        let grants = self.remote.grants();
        if !grants.answer && !grants.start {
            return self.remote.answer(&call.reply, Reply::Json(403, json!({ "error": "this device may not say" })));
        }
        if ROUTING.compare_exchange(false, true, SeqCst, SeqCst).is_err() {
            let busy = json!({ "error": "the router is busy with another say: send it again" });
            // A clip's words are kept: heard once, said again without it.
            let words = if let Ask::Say { text, .. } = &call.ask { text.as_str() } else { "" };
            return self.remote.answer(&call.reply, with_words(Reply::Json(503, busy), words));
        }
        let routing = Routing;
        // The device stops waiting then; a router started later would answer no one.
        let gives_up = Instant::now() + ROUTE_TIMEOUT.saturating_sub(call.age());
        let Ask::Say { text, context, propose } = call.ask else { return };
        let context =
            remote_say::Context { task: context.task, pane: context.pane, repo: context.repo, note: context.note };
        // A repository cloned since the last scan is a candidate, as `remote_file` reads them.
        self.model.update(Action::SetRepos { repos: crate::repos::scan() }.sent_by(Origin::System));
        let token = self.remote.running.as_ref().map_or("", |running| running.token.as_str());
        let input = self.model.remote_say_input(&text, &context, grants, &|row| super::hidden(row, token));
        let reply = call.reply;
        let (by, mode) = (self.model.dispatcher(false), self.model.dispatcher_mode().flag());
        // Tools only for a device as strong as the user (it may start and steer agents), and never
        // for a preview: a proposal acts on nothing.
        let tools = grants.control && grants.start && !propose;
        cx.spawn_in(window, async move |this, cx| {
            let answer = cx
                .background_executor()
                .spawn(async move {
                    let _routing = routing;
                    if Instant::now() >= gives_up {
                        return Err("the device stopped waiting".into());
                    }
                    route(&input, by, mode, tools)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (answer, job) = match answer {
                    Ok((answer, job)) => (Ok(answer), job),
                    Err(why) => (Err(why), None),
                };
                // Words or a note holding the device's pass are kept nowhere: neither title nor session.
                let token = this.remote.running.as_ref().map_or("", |running| running.token.as_str());
                let said = format!("{text}\n{}", context.note.as_deref().unwrap_or_default());
                match job {
                    Some(job) if super::hidden(&said, token) != said => job.dropped(),
                    Some(job) => drop(this.dispatch(job.filed(&text), Origin::System, window, cx)),
                    None => {}
                }
                // Through the replies' one gate: the words may hold a live pass.
                let routed = this.remote_routed(answer, &text, &context, propose);
                this.remote.answer(&reply, with_words(routed, &text));
            });
        })
        .detach();
    }

    /// The router's answer checked against the model as it is now: `{"decision", "line", "apply"}`,
    /// or 403 with the decision when the device may not carry it out, or 503 when the router failed.
    fn remote_routed(
        &self,
        answer: Result<String, String>,
        words: &str,
        context: &remote_say::Context,
        propose: bool,
    ) -> Reply {
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => return Reply::Json(503, json!({ "error": format!("the router: {why}") })),
        };
        let (decision, apply) = self.model.remote_say_decide(&answer, words, context, self.remote.grants());
        let mut show = self.model.remote_say_shown(&decision, self.remote.grants());
        // A pass in the words is hidden by the gate: a request with `[hidden]` in it is none to send.
        let token = self.remote.running.as_ref().map_or("", |running| running.token.as_str());
        let body = show.body.as_ref().map(|body| body.to_string());
        if body.is_some_and(|body| super::hidden(&body, token) != body) {
            (show.route, show.body) = (None, None);
        }
        if !propose && apply && !decision.allowed(self.remote.grants()) {
            return Reply::Json(
                403,
                json!({ "error": "this device may not do that", "decision": decision, "show": show }),
            );
        }
        Reply::Json(200, json!({ "decision": decision, "line": decision.line(), "apply": apply, "show": show }))
    }
}
